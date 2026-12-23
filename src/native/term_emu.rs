//! Emulador de terminal VT/ANSI mínimo para el frontend nativo.
//!
//! Mantiene una rejilla de `cols × rows` celdas con color de primer plano,
//! fondo y negrita; interpreta secuencias CSI (cursor, borrado, SGR 16/256/true
//! color, pantalla alternativa, región de scroll) y controles básicos. La
//! salida se decodifica como UTF-8 incremental aunque llegue troceada por el
//! WebSocket. No sustituye a xterm.js (no implementa todos los modos), pero
//! cubre shells, editores de texto y `top`/`htop` básicos en 256 colores.
//!
//! Cómo encaja para quien empieza en Rust: `TermEmu` es una máquina de estados
//! pequeña. Los bytes que llegan del PTY se convierten en caracteres Unicode y
//! cada carácter pasa por `feed_char`, que según `state` decide si se pinta tal
//! cual (`ground`) o forma parte de un escape/CSI/OSC. Las celdas viven en un
//! `Vec<TermCell>` plano de `cols * rows` elementos (fila mayor × columnas +
//! columna). Todo es propiedad del struct: no hay hilos ni estado global.

use eframe::egui::Color32;

/// Una celda de la rejilla: qué carácter dibujar y con qué estilo.
///
/// Los colores son `Option<Color32>`: `None` significa «color por defecto del
/// terminal», no transparente. Se deriva `Copy` para poder copiar celdas sin
/// moverlas ni clonar memoria.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) struct TermCell {
    pub ch: char,
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
    pub bold: bool,
}

/// Celda en blanco: espacio sin color explícito ni negrita.
impl Default for TermCell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: None,
            bg: None,
            bold: false,
        }
    }
}

/// Estado completo del emulador de terminal.
///
/// Los campos públicos permiten al renderizador egui leer la rejilla y el
/// cursor; los privados guardan el estado de interpretación de secuencias y la
/// decodificación incremental de UTF-8.
#[derive(Clone)]
pub(in crate::native) struct TermEmu {
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<TermCell>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    fg: Option<Color32>,
    bg: Option<Color32>,
    bold: bool,
    /// Si el último carácter se escribió en la última columna, el siguiente
    /// provoca primero un salto de línea (wrap diferido como en VT).
    wrap_pending: bool,
    saved_cursor: (usize, usize),
    /// Pantalla alternativa guardada (rejilla original + cursor) para
    /// aplicaciones como `less`, `vim` o `htop`.
    alt: Option<(Vec<TermCell>, usize, usize)>,
    /// Bytes incompletos de una secuencia UTF-8 que llegó partida entre
    /// mensajes del WebSocket; se conservan hasta completar el carácter.
    pending_utf8: Vec<u8>,
    /// Estado del analizador: 0=ground, 1=escape, 2=CSI, 3=OSC,
    /// 4=esperando `\\` tras ESC dentro de OSC, 5=ignorando secuencia con
    /// parámetros intermedios no soportados.
    state: u8,
    /// Parámetros numéricos en bruto de la secuencia CSI en curso.
    csi_params: String,
    /// La CSI empezó por `?`, es decir, un modo privado (`?25h`, `?1049h`...).
    csi_private: bool,
}

impl TermEmu {
    /// Crea un emulador de `cols × rows` celdas en blanco (mínimo 2×2).
    pub(in crate::native) fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(2);
        Self {
            cols,
            rows,
            grid: vec![TermCell::default(); cols * rows],
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: true,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            fg: None,
            bg: None,
            bold: false,
            wrap_pending: false,
            saved_cursor: (0, 0),
            alt: None,
            pending_utf8: Vec::new(),
            state: 0,
            csi_params: String::new(),
            csi_private: false,
        }
    }

    /// Convierte coordenadas (fila, columna) en el índice lineal de `grid`.
    fn index(&self, row: usize, col: usize) -> usize {
        row * self.cols + col
    }

    /// Celda vacía que respeta el color de fondo activo (así las líneas
    /// nuevas y los borrados conservan el fondo del tema de la aplicación).
    fn blank(&self) -> TermCell {
        TermCell {
            bg: self.bg,
            ..TermCell::default()
        }
    }

    /// Alimenta bytes UTF-8 potencialmente troceados entre mensajes.
    ///
    /// `std::mem::take` deja `pending_utf8` vacío pero se queda con el
    /// contenido anterior (propiedad transferida) para anteponerlo a los bytes
    /// nuevos. Luego se recorre el buffer con `from_utf8`: si todo es válido
    /// se procesa; si hay un prefijo válido, se procesa y se avanza; si el
    /// error es por bytes incompletos al final (`error_len() == None`), se
    /// guarda la cola para el siguiente `feed_bytes`; si son bytes inválidos de
    /// verdad, se emite el carácter de reemplazo U+FFFD y se descartan.
    pub(in crate::native) fn feed_bytes(&mut self, bytes: &[u8]) {
        let mut data = std::mem::take(&mut self.pending_utf8);
        data.extend_from_slice(bytes);
        let mut i = 0;
        while i < data.len() {
            match std::str::from_utf8(&data[i..]) {
                Ok(text) => {
                    for ch in text.chars() {
                        self.feed_char(ch);
                    }
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0 {
                        if let Ok(text) = std::str::from_utf8(&data[i..i + valid]) {
                            for ch in text.chars() {
                                self.feed_char(ch);
                            }
                        }
                        i += valid;
                    }
                    match err.error_len() {
                        // Secuencia UTF-8 inválida: carácter de reemplazo.
                        Some(len) => {
                            self.feed_char('\u{FFFD}');
                            i += len;
                        }
                        // Fin truncado: esperar más bytes en la próxima llamada.
                        None => {
                            self.pending_utf8 = data[i..].to_vec();
                            break;
                        }
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(in crate::native) fn feed_str(&mut self, text: &str) {
        self.feed_bytes(text.as_bytes());
    }

    /// Punto de entrada del analizador: reparte cada carácter según el estado
    /// actual. En `ground` se imprime o ejecuta un control; en `escape` se
    /// decide qué secuencia empieza tras ESC; en `csi` se acumulan parámetros
    /// hasta el carácter final; en `osc` se descarta el contenido hasta BEL o
    /// ST (`ESC \`). El estado 5 ignora secuencias con parámetros intermedios
    /// no soportados (p. ej. `ESC ( B` para designar juego de caracteres).
    fn feed_char(&mut self, ch: char) {
        match self.state {
            0 => self.ground(ch),
            1 => self.escape(ch),
            2 => self.csi(ch),
            3 => {
                // OSC: termina con BEL o ST (ESC \).
                if ch == '\x07' {
                    self.state = 0;
                } else if ch == '\x1b' {
                    self.state = 4;
                }
            }
            4 => {
                if ch == '\\' {
                    self.state = 0;
                } else if ch != '\x1b' {
                    self.state = 3;
                }
            }
            _ => self.state = 0,
        }
    }

    /// Texto imprimible y controles C0 básicos (CR, LF, retroceso, tabulador).
    fn ground(&mut self, ch: char) {
        match ch {
            '\x1b' => self.state = 1,
            '\r' => {
                self.cursor_col = 0;
                self.wrap_pending = false;
            }
            '\n' => self.linefeed(),
            '\x08' => {
                self.cursor_col = self.cursor_col.saturating_sub(1);
                self.wrap_pending = false;
            }
            '\t' => {
                // Avanza hasta el siguiente tabulador de 8 columnas.
                let next = ((self.cursor_col / 8) + 1) * 8;
                self.cursor_col = next.min(self.cols - 1);
                self.wrap_pending = false;
            }
            '\x07' => {}
            c if c >= ' ' => self.put_char(c),
            _ => {}
        }
    }

    /// Interpreta el carácter que sigue a ESC.
    fn escape(&mut self, ch: char) {
        self.state = 0;
        match ch {
            '[' => {
                self.state = 2;
                self.csi_params.clear();
                self.csi_private = false;
            }
            // OSC, DCS, SOS, PM y APC: se consumen hasta terminador.
            ']' | 'P' | 'X' | '^' | '_' => self.state = 3,
            // Designación de juego de caracteres / escape intermedio: se ignora.
            '(' | ')' | '*' | '+' | '#' | '%' => self.state = 5,
            '7' => self.save_cursor(),
            '8' => self.restore_cursor(),
            'D' => self.linefeed(),
            'E' => {
                self.cursor_col = 0;
                self.linefeed();
            }
            'M' => self.reverse_index(),
            'c' => self.reset(),
            _ => {}
        }
    }

    /// Acumula la secuencia CSI. Los parámetros son ASCII imprimible entre
    /// `0x30` y `0x3F`; el carácter final (``@`..`~``, p. ej. `H`, `m`, `J`)
    /// dispara el despacho. `?` inicial marca modos privados.
    fn csi(&mut self, ch: char) {
        if ('@'..='~').contains(&ch) {
            let params = self.csi_params.clone();
            let private = self.csi_private;
            self.state = 0;
            self.dispatch_csi(ch, &params, private);
        } else if ch.is_ascii_digit() || matches!(ch, ';' | ':') {
            // Límite defensivo para no crecer sin control ante basura.
            if self.csi_params.len() < 64 {
                self.csi_params.push(ch);
            }
        } else if ch == '?' && self.csi_params.is_empty() {
            self.csi_private = true;
        } else if ch == '\x1b' {
            self.state = 1;
        } else if !(' '..='/').contains(&ch) {
            self.state = 0;
        }
    }

    /// Convierte `"1;31"` en `[1, 31]`. Cada parámetro puede llevar
    /// subparámetros separados por `:` (p. ej. colores); aquí se usa solo la
    /// primera parte y lo vacío/no numérico vale 0.
    fn params(raw: &str) -> Vec<u32> {
        if raw.is_empty() {
            return Vec::new();
        }
        raw.split(';')
            .map(|p| p.split(':').next().unwrap_or("").parse().unwrap_or(0))
            .collect()
    }

    /// Lee el parámetro `i`; en ANSI la ausencia o un 0 significan el valor
    /// por defecto indicado (normalmente 1).
    fn p(params: &[u32], i: usize, default: u32) -> u32 {
        match params.get(i).copied() {
            Some(0) | None => default,
            Some(v) => v,
        }
    }

    /// Ejecuta la secuencia CSI ya parseada (final `final_ch`). El bloque
    /// `private` cubre modos DEC (`CSI ? ... h/l`); el resto son órdenes de
    /// cursor, edición y color estándar.
    fn dispatch_csi(&mut self, final_ch: char, raw: &str, private: bool) {
        let params = Self::params(raw);
        if private {
            let enable = final_ch == 'h';
            if final_ch == 'h' || final_ch == 'l' {
                for &n in &params {
                    match n {
                        25 => self.cursor_visible = enable,
                        // 47/1047/1049: pantalla alternativa.
                        47 | 1047 | 1049 => {
                            if enable {
                                self.enter_alt();
                            } else {
                                self.leave_alt();
                            }
                        }
                        1048 => {
                            if enable {
                                self.save_cursor();
                            } else {
                                self.restore_cursor();
                            }
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        match final_ch {
            // A/B/C/D: mover cursor arriba/abajo/derecha/izquierda.
            'A' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_row = self.cursor_row.saturating_sub(n).max(self.scroll_top);
                self.wrap_pending = false;
            }
            'B' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_row = (self.cursor_row + n).min(self.scroll_bottom);
                self.wrap_pending = false;
            }
            'C' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_col = (self.cursor_col + n).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'D' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_col = self.cursor_col.saturating_sub(n);
                self.wrap_pending = false;
            }
            'E' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_row = (self.cursor_row + n).min(self.scroll_bottom);
                self.cursor_col = 0;
                self.wrap_pending = false;
            }
            'F' => {
                let n = Self::p(&params, 0, 1) as usize;
                self.cursor_row = self.cursor_row.saturating_sub(n).max(self.scroll_top);
                self.cursor_col = 0;
                self.wrap_pending = false;
            }
            'G' | '`' => {
                let col = Self::p(&params, 0, 1) as usize;
                self.cursor_col = (col - 1).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'H' | 'f' => {
                let row = Self::p(&params, 0, 1) as usize;
                let col = Self::p(&params, 1, 1) as usize;
                self.cursor_row = (row - 1).clamp(self.scroll_top, self.scroll_bottom);
                self.cursor_col = (col - 1).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'd' => {
                let row = Self::p(&params, 0, 1) as usize;
                self.cursor_row = (row - 1).clamp(self.scroll_top, self.scroll_bottom);
                self.wrap_pending = false;
            }
            // J: borrar pantalla (0=cursor→fin, 1=inicio→cursor, 2=todo).
            'J' => {
                let mode = params.first().copied().unwrap_or(0);
                match mode {
                    0 => {
                        let start = self.index(self.cursor_row, self.cursor_col);
                        for i in start..self.grid.len() {
                            self.grid[i] = self.blank();
                        }
                    }
                    1 => {
                        let end = self.index(self.cursor_row, self.cursor_col);
                        let blank = self.blank();
                        for cell in self.grid.iter_mut().take(end + 1) {
                            *cell = blank;
                        }
                    }
                    _ => {
                        let blank = self.blank();
                        self.grid.fill(blank);
                    }
                }
            }
            // K: borrar desde/hasta el cursor en la fila actual.
            'K' => {
                let mode = params.first().copied().unwrap_or(0);
                let row_start = self.cursor_row * self.cols;
                let (from, to) = match mode {
                    0 => (row_start + self.cursor_col, row_start + self.cols),
                    1 => (row_start, row_start + self.cursor_col + 1),
                    _ => (row_start, row_start + self.cols),
                };
                let blank = self.blank();
                for i in from..to.min(self.grid.len()) {
                    self.grid[i] = blank;
                }
            }
            // X: blanquear n celdas en la posición del cursor.
            'X' => {
                let n = Self::p(&params, 0, 1) as usize;
                let start = self.index(self.cursor_row, self.cursor_col);
                let end = (start + n).min((self.cursor_row + 1) * self.cols);
                let blank = self.blank();
                for i in start..end {
                    self.grid[i] = blank;
                }
            }
            // P: borrar n caracteres desplazando el resto de la fila a la izquierda.
            'P' => {
                let n = Self::p(&params, 0, 1) as usize;
                let row_start = self.cursor_row * self.cols;
                for col in self.cursor_col..self.cols {
                    let src_col = col + n;
                    let cell = if src_col < self.cols {
                        self.grid[row_start + src_col]
                    } else {
                        self.blank()
                    };
                    self.grid[row_start + col] = cell;
                }
            }
            // @: insertar n celdas en blanco en el cursor desplazando a la derecha.
            '@' => {
                let n = Self::p(&params, 0, 1) as usize;
                let row_start = self.cursor_row * self.cols;
                for col in (self.cursor_col..self.cols).rev() {
                    let dst = row_start + col;
                    let src = if col >= self.cursor_col + n {
                        self.grid[row_start + col - n]
                    } else {
                        self.blank()
                    };
                    self.grid[dst] = src;
                }
            }
            // L: insertar líneas en blanco dentro de la región de scroll.
            'L' => {
                let n = Self::p(&params, 0, 1) as usize;
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    for _ in 0..n {
                        let blank = self.blank();
                        let at = self.cursor_row * self.cols;
                        self.grid.splice(at..at, vec![blank; self.cols]);
                        let cut = (self.scroll_bottom + 1) * self.cols;
                        self.grid.drain(cut..cut + self.cols);
                    }
                }
            }
            // M: borrar líneas dentro de la región de scroll.
            'M' => {
                let n = Self::p(&params, 0, 1) as usize;
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    for _ in 0..n {
                        let blank = self.blank();
                        let at = self.cursor_row * self.cols;
                        self.grid.drain(at..at + self.cols);
                        let insert = self.scroll_bottom * self.cols;
                        self.grid.splice(insert..insert, vec![blank; self.cols]);
                    }
                }
            }
            // S/T: desplazar contenido hacia arriba/abajo.
            'S' => self.scroll_up(Self::p(&params, 0, 1) as usize),
            'T' => self.scroll_down(Self::p(&params, 0, 1) as usize),
            // r: fijar la región de scroll (DECSTBM), filas 1-indexadas.
            'r' => {
                let top = Self::p(&params, 0, 1) as usize;
                let bottom = {
                    let b = params.get(1).copied().unwrap_or(self.rows as u32) as usize;
                    if b == 0 || b > self.rows {
                        self.rows
                    } else {
                        b
                    }
                };
                if top >= 1 && bottom > top && bottom <= self.rows {
                    self.scroll_top = top - 1;
                    self.scroll_bottom = bottom - 1;
                    self.cursor_row = self.scroll_top;
                    self.cursor_col = 0;
                    self.wrap_pending = false;
                }
            }
            // s/u: guardar/restaurar cursor.
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            // m: SGR (colores y atributos de texto).
            'm' => self.sgr(&params),
            'h' | 'l' => {}
            _ => {}
        }
    }

    /// Aplica SGR (`CSI ... m`). Recorre los parámetros en grupo porque
    /// `38;5;n` (256 colores) y `38;2;r;g;b` (true color) consumen varios.
    fn sgr(&mut self, params: &[u32]) {
        if params.is_empty() {
            self.fg = None;
            self.bg = None;
            self.bold = false;
            return;
        }
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => {
                    self.fg = None;
                    self.bg = None;
                    self.bold = false;
                }
                1 => self.bold = true,
                2 => self.bold = false,
                22 => self.bold = false,
                // 30..37 / 40..47: colores base de texto / fondo.
                30..=37 => self.fg = Some(indexed_color((params[i] - 30) as u8)),
                39 => self.fg = None,
                40..=47 => self.bg = Some(indexed_color((params[i] - 40) as u8)),
                49 => self.bg = None,
                // 90..97 / 100..107: variantes brillantes.
                90..=97 => self.fg = Some(indexed_color((params[i] - 90 + 8) as u8)),
                100..=107 => self.bg = Some(indexed_color((params[i] - 100 + 8) as u8)),
                38 | 48 => {
                    let is_fg = params[i] == 38;
                    let color = match (params.get(i + 1), params.get(i + 2)) {
                        (Some(5), Some(n)) => {
                            i += 2;
                            Some(indexed_color((*n).min(255) as u8))
                        }
                        (Some(2), Some(r)) => {
                            let g = params.get(i + 3).copied().unwrap_or(0);
                            let b = params.get(i + 4).copied().unwrap_or(0);
                            i += 4;
                            Some(Color32::from_rgb(
                                (*r).min(255) as u8,
                                g.min(255) as u8,
                                b.min(255) as u8,
                            ))
                        }
                        _ => None,
                    };
                    if let Some(color) = color {
                        if is_fg {
                            self.fg = Some(color);
                        } else {
                            self.bg = Some(color);
                        }
                    }
                }
                7 => std::mem::swap(&mut self.fg, &mut self.bg),
                _ => {}
            }
            i += 1;
        }
    }

    /// Escribe un carácter en la celda del cursor con el estilo activo y
    /// avanza la columna. Si el cursor ya estaba al final de la fila
    /// (`wrap_pending`), primero coloca la columna a 0 y hace un salto de
    /// línea; así el wrap solo ocurre cuando llega el carácter siguiente.
    fn put_char(&mut self, ch: char) {
        if self.wrap_pending {
            self.cursor_col = 0;
            self.linefeed();
        }
        let idx = self.index(self.cursor_row, self.cursor_col);
        self.grid[idx] = TermCell {
            ch,
            fg: self.fg,
            bg: self.bg,
            bold: self.bold,
        };
        if self.cursor_col + 1 >= self.cols {
            self.cursor_col = self.cols - 1;
            self.wrap_pending = true;
        } else {
            self.cursor_col += 1;
        }
    }

    /// Salto de línea: baja una fila o desplaza la región si ya está en el
    /// borde inferior (`scroll_bottom`).
    fn linefeed(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    /// Índice inverso (RI): sube una fila o desplaza hacia abajo en el borde
    /// superior.
    fn reverse_index(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

    /// Desplaza la región de scroll `n` filas hacia arriba, rellenando con
    /// celdas en blanco al final. Usa operaciones sobre el `Vec` plano de la
    /// rejilla: `drain` quita una fila y `splice` inserta otra.
    fn scroll_up(&mut self, n: usize) {
        if self.scroll_bottom >= self.rows {
            return;
        }
        let n = n.min(self.scroll_bottom - self.scroll_top + 1);
        for _ in 0..n {
            let blank = self.blank();
            let top = self.scroll_top * self.cols;
            self.grid.drain(top..top + self.cols);
            let insert = self.scroll_bottom * self.cols;
            self.grid.splice(insert..insert, vec![blank; self.cols]);
        }
    }

    /// Desplaza la región de scroll `n` filas hacia abajo, rellenando con
    /// celdas en blanco arriba.
    fn scroll_down(&mut self, n: usize) {
        if self.scroll_bottom >= self.rows {
            return;
        }
        let n = n.min(self.scroll_bottom - self.scroll_top + 1);
        for _ in 0..n {
            let blank = self.blank();
            let bottom = self.scroll_bottom * self.cols;
            self.grid.drain(bottom..bottom + self.cols);
            let top = self.scroll_top * self.cols;
            self.grid.splice(top..top, vec![blank; self.cols]);
        }
    }

    /// Guarda la posición del cursor (DECSC / CSI s).
    fn save_cursor(&mut self) {
        self.saved_cursor = (self.cursor_row, self.cursor_col);
    }

    /// Restaura la posición guardada, limitándola a la rejilla actual.
    fn restore_cursor(&mut self) {
        self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
        self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
        self.wrap_pending = false;
    }

    /// Entra en la pantalla alternativa: aparta la rejilla principal en
    /// `self.alt` y deja una rejilla nueva en blanco. `std::mem::replace`
    /// intercambia el `Vec` sin clonarlo, moviendo la propiedad del antiguo.
    fn enter_alt(&mut self) {
        if self.alt.is_some() {
            return;
        }
        let old_grid = std::mem::replace(
            &mut self.grid,
            vec![TermCell::default(); self.cols * self.rows],
        );
        self.alt = Some((old_grid, self.cursor_row, self.cursor_col));
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.wrap_pending = false;
    }

    /// Sale de la pantalla alternativa y recupera la rejilla y cursor
    /// guardados en `self.alt` (si los hay).
    fn leave_alt(&mut self) {
        if let Some((old_grid, row, col)) = self.alt.take() {
            self.grid = old_grid;
            self.cursor_row = row;
            self.cursor_col = col;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.wrap_pending = false;
        }
    }

    /// Reinicia el terminal a su estado inicial (ESC c): borra la rejilla,
    /// descarta la pantalla alternativa y limpia el estado del analizador.
    pub(in crate::native) fn reset(&mut self) {
        self.grid.fill(TermCell::default());
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.cursor_visible = true;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.fg = None;
        self.bg = None;
        self.bold = false;
        self.wrap_pending = false;
        self.alt = None;
        self.saved_cursor = (0, 0);
        self.state = 0;
        self.pending_utf8.clear();
        self.csi_params.clear();
        self.csi_private = false;
    }

    /// Línea completa como texto plano (para pruebas y copia).
    /// Solo existe en compilaciones de test (`#[cfg(test)]`).
    #[cfg(test)]
    pub(in crate::native) fn line_text(&self, row: usize) -> String {
        if row >= self.rows {
            return String::new();
        }
        let start = row * self.cols;
        self.grid[start..start + self.cols]
            .iter()
            .map(|c| c.ch)
            .collect::<String>()
            .trim_end()
            .to_string()
    }
}

/// Convierte un índice de color ANSI (0..=255) a RGB:
/// 0..16 = paleta base, 16..232 = cubo 6×6×6 y 232..256 = escala de grises.
pub(in crate::native) fn indexed_color(n: u8) -> Color32 {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (36, 114, 200),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    if n < 16 {
        let c = BASE[n as usize];
        Color32::from_rgb(c.0, c.1, c.2)
    } else if n < 232 {
        let n = n - 16;
        let levels = [0u8, 95, 135, 175, 215, 255];
        let r = levels[(n / 36) as usize];
        let g = levels[((n / 6) % 6) as usize];
        let b = levels[(n % 6) as usize];
        Color32::from_rgb(r, g, b)
    } else {
        let v = 8 + (n - 232) * 10;
        Color32::from_rgb(v, v, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escribe_lineas_y_deshace_crlf() {
        let mut t = TermEmu::new(20, 4);
        t.feed_str("hola\r\nmundo");
        assert_eq!(t.line_text(0), "hola");
        assert_eq!(t.line_text(1), "mundo");
        assert_eq!(t.cursor_row, 1);
        assert_eq!(t.cursor_col, 5);
    }

    #[test]
    fn interpreta_colores_y_movimiento() {
        let mut t = TermEmu::new(20, 4);
        t.feed_str("\x1b[1;31mrojo\x1b[0m \x1b[4;5Hok");
        assert!(t.grid[0].bold);
        assert_eq!(t.grid[0].fg, Some(Color32::from_rgb(205, 49, 49)));
        assert_eq!(t.line_text(3), "    ok");
        assert_eq!(t.grid[3 * 20 + 4].ch, 'o');
        assert_eq!(t.grid[3 * 20 + 4].fg, None);
    }

    #[test]
    fn borra_pantalla_y_usa_alternativa() {
        let mut t = TermEmu::new(10, 3);
        t.feed_str("uno\r\ndos");
        t.feed_str("\x1b[?1049h");
        assert_eq!(t.line_text(0), "");
        t.feed_str("alt");
        assert_eq!(t.line_text(0), "alt");
        t.feed_str("\x1b[?1049l");
        assert_eq!(t.line_text(0), "uno");
        assert_eq!(t.line_text(1), "dos");
        t.feed_str("\x1b[2J");
        assert_eq!(t.line_text(0), "");
    }

    #[test]
    fn decodifica_utf8_troceado_y_rgb() {
        let mut t = TermEmu::new(12, 2);
        let bytes = "ñ\x1b[38;2;1;2;3mX".as_bytes();
        t.feed_bytes(&bytes[..1]);
        t.feed_bytes(&bytes[1..]);
        assert_eq!(t.grid[0].ch, 'ñ');
        assert_eq!(t.grid[1].ch, 'X');
        assert_eq!(t.grid[1].fg, Some(Color32::from_rgb(1, 2, 3)));
    }

    #[test]
    fn color_256_y_scroll() {
        let mut t = TermEmu::new(8, 2);
        t.feed_str("\x1b[38;5;196mA\r\nB\r\nC");
        assert_eq!(t.grid[0].fg, Some(indexed_color(196)));
        assert_eq!(t.line_text(0), "B");
        assert_eq!(t.line_text(1), "C");
    }
}
