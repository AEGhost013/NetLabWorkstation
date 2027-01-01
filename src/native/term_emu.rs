//! Emulador de terminal VT/ANSI mínimo para el frontend nativo.
//!
//! Mantiene una rejilla de `cols × rows` celdas con color de primer plano,
//! fondo y negrita; interpreta secuencias CSI (cursor, borrado, SGR 16/256/true
//! color, pantalla alternativa, región de scroll) y controles básicos. La
//! salida se decodifica como UTF-8 incremental aunque llegue troceada por el
//! WebSocket. Es deliberadamente mínimo (no implementa todos los modos), pero
//! cubre shells, editores de texto y `top`/`htop` básicos en 256 colores.

use eframe::egui::Color32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) struct TermCell {
    pub ch: char,
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
    pub bold: bool,
}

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

#[derive(Clone)]
pub(in crate::native) struct TermEmu {
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<TermCell>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    pub cursor_keys_app: bool,
    pub bracketed_paste: bool,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    fg: Option<Color32>,
    bg: Option<Color32>,
    bold: bool,
    wrap_pending: bool,
    saved_cursor: (usize, usize),
    alt: Option<(Vec<TermCell>, usize, usize)>,
    pending_utf8: Vec<u8>,
    state: u8,
    csi_params: String,
    csi_private: bool,
}

impl TermEmu {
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
            cursor_keys_app: false,
            bracketed_paste: false,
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

    /// Redimensiona la rejilla conservando el contenido en la esquina
    /// superior izquierda y recortando o rellenando con celdas vacías. El
    /// cursor y la región de scroll se ajustan al nuevo tamaño.
    pub(in crate::native) fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(2);
        let rows = rows.max(2);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let old_cols = self.cols;
        let old_rows = self.rows;
        Self::resize_grid(&mut self.grid, old_cols, old_rows, cols, rows);
        if let Some((alt_grid, row, col)) = self.alt.as_mut() {
            Self::resize_grid(alt_grid, old_cols, old_rows, cols, rows);
            *row = (*row).min(rows - 1);
            *col = (*col).min(cols - 1);
        }
        self.cols = cols;
        self.rows = rows;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
        self.saved_cursor = (
            self.saved_cursor.0.min(rows - 1),
            self.saved_cursor.1.min(cols - 1),
        );
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.wrap_pending = false;
    }

    fn resize_grid(
        grid: &mut Vec<TermCell>,
        old_cols: usize,
        old_rows: usize,
        new_cols: usize,
        new_rows: usize,
    ) {
        let mut next = vec![TermCell::default(); new_cols * new_rows];
        let copy_rows = old_rows.min(new_rows);
        let copy_cols = old_cols.min(new_cols);
        for row in 0..copy_rows {
            for col in 0..copy_cols {
                next[row * new_cols + col] = grid[row * old_cols + col];
            }
        }
        *grid = next;
    }

    fn index(&self, row: usize, col: usize) -> usize {
        row * self.cols + col
    }

    fn blank(&self) -> TermCell {
        TermCell {
            bg: self.bg,
            ..TermCell::default()
        }
    }

    /// Alimenta bytes UTF-8 potencialmente troceados entre mensajes.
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
                        Some(len) => {
                            self.feed_char('\u{FFFD}');
                            i += len;
                        }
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
                let next = ((self.cursor_col / 8) + 1) * 8;
                self.cursor_col = next.min(self.cols - 1);
                self.wrap_pending = false;
            }
            '\x07' => {}
            c if c >= ' ' => self.put_char(c),
            _ => {}
        }
    }

    fn escape(&mut self, ch: char) {
        self.state = 0;
        match ch {
            '[' => {
                self.state = 2;
                self.csi_params.clear();
                self.csi_private = false;
            }
            ']' | 'P' | 'X' | '^' | '_' => self.state = 3,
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

    fn csi(&mut self, ch: char) {
        if ('@'..='~').contains(&ch) {
            let params = self.csi_params.clone();
            let private = self.csi_private;
            self.state = 0;
            self.dispatch_csi(ch, &params, private);
        } else if ch.is_ascii_digit() || matches!(ch, ';' | ':') {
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

    fn params(raw: &str) -> Vec<u32> {
        if raw.is_empty() {
            return Vec::new();
        }
        raw.split(';')
            .map(|p| p.split(':').next().unwrap_or("").parse().unwrap_or(0))
            .collect()
    }

    fn p(params: &[u32], i: usize, default: u32) -> u32 {
        match params.get(i).copied() {
            Some(0) | None => default,
            Some(v) => v,
        }
    }

    fn dispatch_csi(&mut self, final_ch: char, raw: &str, private: bool) {
        let params = Self::params(raw);
        if private {
            let enable = final_ch == 'h';
            if final_ch == 'h' || final_ch == 'l' {
                for &n in &params {
                    match n {
                        1 => self.cursor_keys_app = enable,
                        25 => self.cursor_visible = enable,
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
                        2004 => self.bracketed_paste = enable,
                        _ => {}
                    }
                }
            }
            return;
        }
        match final_ch {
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
            'X' => {
                let n = Self::p(&params, 0, 1) as usize;
                let start = self.index(self.cursor_row, self.cursor_col);
                let end = (start + n).min((self.cursor_row + 1) * self.cols);
                let blank = self.blank();
                for i in start..end {
                    self.grid[i] = blank;
                }
            }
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
            'S' => self.scroll_up(Self::p(&params, 0, 1) as usize),
            'T' => self.scroll_down(Self::p(&params, 0, 1) as usize),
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
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            'm' => self.sgr(&params),
            'h' | 'l' => {}
            _ => {}
        }
    }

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
                30..=37 => self.fg = Some(indexed_color((params[i] - 30) as u8)),
                39 => self.fg = None,
                40..=47 => self.bg = Some(indexed_color((params[i] - 40) as u8)),
                49 => self.bg = None,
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

    fn linefeed(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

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

    fn save_cursor(&mut self) {
        self.saved_cursor = (self.cursor_row, self.cursor_col);
    }

    fn restore_cursor(&mut self) {
        self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
        self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
        self.wrap_pending = false;
    }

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

    pub(in crate::native) fn reset(&mut self) {
        self.grid.fill(TermCell::default());
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.cursor_visible = true;
        self.cursor_keys_app = false;
        self.bracketed_paste = false;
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

    /// Normaliza dos coordenadas `(fila, columna)` en orden `(inicio, fin)`.
    pub(in crate::native) fn normalize_selection(
        a: (usize, usize),
        b: (usize, usize),
    ) -> ((usize, usize), (usize, usize)) {
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    /// Extrae el texto plano comprendido entre dos coordenadas `(fila, columna)`.
    pub(in crate::native) fn selected_text(&self, a: (usize, usize), b: (usize, usize)) -> String {
        if self.rows == 0 || self.cols == 0 {
            return String::new();
        }
        let ((r0, c0), (r1, c1)) = Self::normalize_selection(a, b);
        let r0 = r0.min(self.rows - 1);
        let r1 = r1.min(self.rows - 1);
        let c0 = c0.min(self.cols - 1);
        let c1 = c1.min(self.cols - 1);
        let mut lines = Vec::with_capacity(r1 - r0 + 1);
        for row in r0..=r1 {
            let start_col = if row == r0 { c0 } else { 0 };
            let end_col = if row == r1 { c1 } else { self.cols - 1 };
            if start_col > end_col {
                lines.push(String::new());
                continue;
            }
            let base = row * self.cols;
            let line: String = self.grid[base + start_col..=base + end_col]
                .iter()
                .map(|c| c.ch)
                .collect();
            lines.push(line.trim_end_matches(' ').to_string());
        }
        lines.join("\n")
    }

    /// Devuelve el rango `(inicio, fin)` de la palabra no-blanca bajo `(row, col)`.
    pub(in crate::native) fn word_range_at(
        &self,
        row: usize,
        col: usize,
    ) -> Option<((usize, usize), (usize, usize))> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        let base = row * self.cols;
        if self.grid[base + col].ch.is_whitespace() {
            return None;
        }
        let mut start = col;
        while start > 0 && !self.grid[base + start - 1].ch.is_whitespace() {
            start -= 1;
        }
        let mut end = col;
        while end + 1 < self.cols && !self.grid[base + end + 1].ch.is_whitespace() {
            end += 1;
        }
        Some(((row, start), (row, end)))
    }

    /// Línea completa como texto plano (para pruebas y copia).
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

    #[test]
    fn modos_privados_decckm_y_bracketed_paste() {
        let mut t = TermEmu::new(8, 2);
        assert!(!t.cursor_keys_app);
        assert!(!t.bracketed_paste);
        t.feed_str("\x1b[?1h\x1b[?2004h");
        assert!(t.cursor_keys_app);
        assert!(t.bracketed_paste);
        t.feed_str("\x1b[?1l\x1b[?2004l");
        assert!(!t.cursor_keys_app);
        assert!(!t.bracketed_paste);
        t.feed_str("\x1b[?1;2004h");
        assert!(t.cursor_keys_app);
        assert!(t.bracketed_paste);
        t.reset();
        assert!(!t.cursor_keys_app);
        assert!(!t.bracketed_paste);
    }

    #[test]
    fn redimensiona_conserva_contenido_y_ajusta_cursor() {
        let mut t = TermEmu::new(6, 2);
        t.feed_str("hola\r\nmundo!");
        t.resize(10, 4);
        assert_eq!(t.cols, 10);
        assert_eq!(t.rows, 4);
        assert_eq!(t.line_text(0), "hola");
        assert_eq!(t.line_text(1), "mundo!");
        assert_eq!(t.cursor_row, 1);
        assert_eq!(t.cursor_col, 5);
        t.feed_str("\r\n\r\nabajo");
        assert_eq!(t.line_text(3), "abajo");
        t.resize(4, 2);
        assert_eq!(t.cols, 4);
        assert_eq!(t.rows, 2);
        assert_eq!(t.line_text(0), "hola");
        assert_eq!(t.line_text(1), "mund");
        assert!(t.cursor_row < 2);
        assert!(t.cursor_col < 4);
    }

    #[test]
    fn redimensiona_tambien_la_pantalla_alternativa() {
        let mut t = TermEmu::new(8, 3);
        t.feed_str("main\r\ndos");
        t.feed_str("\x1b[?1049h");
        t.feed_str("alt");
        t.resize(12, 4);
        assert_eq!(t.line_text(0), "alt");
        t.feed_str("\x1b[?1049l");
        assert_eq!(t.line_text(0), "main");
        assert_eq!(t.line_text(1), "dos");
    }

    #[test]
    fn extrae_seleccion_y_palabra_bajo_cursor() {
        let mut t = TermEmu::new(20, 3);
        t.feed_str("ping 192.168.1.10\r\nok");
        assert_eq!(t.selected_text((0, 16), (0, 5)), "192.168.1.10");
        assert_eq!(t.selected_text((0, 5), (1, 1)), "192.168.1.10\nok");
        assert_eq!(t.word_range_at(0, 8), Some(((0, 5), (0, 16))));
        assert_eq!(t.word_range_at(0, 4), None);
    }
}
