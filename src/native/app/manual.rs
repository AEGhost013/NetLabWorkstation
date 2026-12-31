//! Manual de usuario integrado: documentos Markdown del repositorio y
//! renderizador ligero para títulos, listas, tablas, citas y bloques de código.

use super::help;
use super::*;
use eframe::egui;

/// Documento embebido en el binario para consulta sin conexión.
struct ManualDoc {
    title: &'static str,
    content: &'static str,
}

const MANUAL_DOCS: &[ManualDoc] = &[
    ManualDoc {
        title: "Guía rápida (README)",
        content: include_str!("../../../README.md"),
    },
    ManualDoc {
        title: "Índice de documentación",
        content: include_str!("../../../docs/README.md"),
    },
    ManualDoc {
        title: "01 · Arquitectura",
        content: include_str!("../../../docs/01-arquitectura.md"),
    },
    ManualDoc {
        title: "02 · Instalación",
        content: include_str!("../../../docs/02-instalacion.md"),
    },
    ManualDoc {
        title: "03 · CLI",
        content: include_str!("../../../docs/03-cli.md"),
    },
    ManualDoc {
        title: "04 · API REST/WebSocket",
        content: include_str!("../../../docs/04-api.md"),
    },
    ManualDoc {
        title: "05 · Modelo de datos",
        content: include_str!("../../../docs/05-modelo-datos.md"),
    },
    ManualDoc {
        title: "06 · Supervisor y red",
        content: include_str!("../../../docs/06-supervisor-red.md"),
    },
    ManualDoc {
        title: "07 · Frontend nativo",
        content: include_str!("../../../docs/07-frontend.md"),
    },
    ManualDoc {
        title: "08 · Plugins",
        content: include_str!("../../../docs/08-plugins.md"),
    },
    ManualDoc {
        title: "09 · Servidor MCP",
        content: include_str!("../../../docs/09-mcp.md"),
    },
    ManualDoc {
        title: "10 · Seguridad",
        content: include_str!("../../../docs/10-seguridad.md"),
    },
    ManualDoc {
        title: "11 · Tests y desarrollo",
        content: include_str!("../../../docs/11-tests-desarrollo.md"),
    },
    ManualDoc {
        title: "12 · Roadmap",
        content: include_str!("../../../docs/12-roadmap.md"),
    },
    ManualDoc {
        title: "Plan de reorganización",
        content: include_str!("../../../docs/plan-reorganizacion.md"),
    },
    ManualDoc {
        title: "Histórico de roadmap",
        content: include_str!("../../../roadmap.md"),
    },
];

/// Número de documentos disponibles en el manual.
pub(in crate::native) fn manual_doc_count() -> usize {
    MANUAL_DOCS.len()
}

/// Título de un documento del manual, con índice acotado.
fn doc_title(index: usize) -> &'static str {
    MANUAL_DOCS
        .get(index)
        .map(|doc| doc.title)
        .unwrap_or("Documento")
}

impl NativeApp {
    /// Ventana movible y redimensionable del Manual de usuario.
    pub(in crate::native) fn show_manual_window(&mut self, ctx: &egui::Context) {
        if !self.show_manual {
            return;
        }
        let mut open = true;
        let selected = self.manual_doc.min(manual_doc_count().saturating_sub(1));
        let mut next_doc = selected;
        let mut filter = self.manual_filter.clone();

        egui::Window::new(format!(
            "{}  Manual de usuario",
            egui_phosphor::regular::BOOK_OPEN_TEXT
        ))
        .movable(true)
        .collapsible(false)
        .resizable(true)
        .default_size([960.0, 660.0])
        .min_size([560.0, 360.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                // Índice lateral con filtro.
                let index_width = 230.0_f32.min(ui.available_width() * 0.32);
                let index_height = ui.available_height().max(120.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(index_width, index_height),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(egui_phosphor::regular::MAGNIFYING_GLASS)
                                    .color(palette().muted),
                            );
                            let search = ui.add(
                                egui::TextEdit::singleline(&mut filter)
                                    .desired_width((index_width - 40.0).max(80.0))
                                    .hint_text("Filtrar documentos"),
                            );
                            help::note(
                                ui,
                                &search,
                                "Filtra el índice del manual por título de documento",
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .id_salt("manual-index-scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let needle = filter.trim().to_lowercase();
                                for (index, doc) in MANUAL_DOCS.iter().enumerate() {
                                    if !needle.is_empty()
                                        && !doc.title.to_lowercase().contains(&needle)
                                    {
                                        continue;
                                    }
                                    let response = ui.selectable_label(index == selected, doc.title);
                                    if help::clicked(
                                        ui,
                                        &response,
                                        &format!("Documento: {}", doc.title),
                                        &format!("Abrir «{}» en el manual integrado", doc.title),
                                        "Muestra este documento Markdown en el visor de la derecha sin salir de la aplicación.",
                                    ) {
                                        next_doc = index;
                                    }
                                }
                            });
                    },
                );
                ui.separator();
                // Visor Markdown a la derecha.
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width().max(200.0));
                    ui.horizontal(|ui| {
                        ui.heading(doc_title(next_doc));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} / {}",
                                        next_doc + 1,
                                        manual_doc_count()
                                    ))
                                    .small()
                                    .color(palette().muted),
                                );
                            },
                        );
                    });
                    ui.separator();
                    let content = MANUAL_DOCS
                        .get(next_doc)
                        .map(|doc| doc.content)
                        .unwrap_or("");
                    egui::ScrollArea::vertical()
                        .id_salt(("manual-doc-scroll", next_doc))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            render_markdown(ui, content);
                        });
                });
            });
        });

        self.manual_doc = next_doc;
        self.manual_filter = filter;
        if !open {
            self.show_manual = false;
        }
    }
}

/* ---------------- renderizador Markdown ligero ---------------- */

#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineStyle {
    Plain,
    Bold,
    Code,
    Link,
}

/// Renderiza un documento Markdown con los elementos habituales de la
/// documentación del proyecto (títulos, párrafos, listas, tablas, citas,
/// separadores y bloques de código cercados).
pub(in crate::native) fn render_markdown(ui: &mut egui::Ui, source: &str) {
    let mut lines = source.lines().peekable();
    let mut in_code = false;
    let mut code = String::new();
    let mut paragraph: Vec<String> = Vec::new();

    let flush_paragraph = |ui: &mut egui::Ui, paragraph: &mut Vec<String>| {
        if paragraph.is_empty() {
            return;
        }
        let text = paragraph.join(" ");
        paragraph.clear();
        ui.horizontal_wrapped(|ui| {
            render_inline(ui, text.trim());
        });
        ui.add_space(4.0);
    };

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            flush_paragraph(ui, &mut paragraph);
            if in_code {
                render_code_block(ui, &code);
                code.clear();
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }

        if trimmed.is_empty() {
            flush_paragraph(ui, &mut paragraph);
            continue;
        }

        // Comentarios HTML y etiquetas sueltas de la documentación.
        if trimmed.starts_with("<!--") {
            while !trimmed.contains("-->") {
                if lines.next().is_none() {
                    break;
                }
            }
            continue;
        }

        if trimmed.starts_with('#') {
            flush_paragraph(ui, &mut paragraph);
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            let title = trimmed
                .trim_start_matches('#')
                .trim()
                .trim_end_matches('#')
                .trim();
            let size = match level {
                1 => 21.0,
                2 => 18.0,
                3 => 16.0,
                4 => 14.5,
                _ => 13.5,
            };
            ui.add_space(if level <= 2 { 7.0 } else { 4.0 });
            ui.horizontal_wrapped(|ui| {
                render_inline_styled(ui, title, size, true);
            });
            if level <= 2 {
                ui.separator();
            }
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            flush_paragraph(ui, &mut paragraph);
            ui.separator();
            continue;
        }

        // Tabla Markdown: fila de encabezado, separador y filas de datos.
        if trimmed.starts_with('|') && trimmed.contains('|') {
            flush_paragraph(ui, &mut paragraph);
            let mut table_lines = vec![trimmed.to_string()];
            while let Some(next) = lines.peek() {
                if next.trim_start().starts_with('|') {
                    table_lines.push(next.trim().to_string());
                    lines.next();
                } else {
                    break;
                }
            }
            render_table(ui, &table_lines);
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix('>') {
            flush_paragraph(ui, &mut paragraph);
            let text = quote.trim();
            if !text.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(egui_phosphor::regular::LINE_VERTICAL)
                            .color(palette().accent),
                    );
                    render_inline_muted(ui, text);
                });
            }
            continue;
        }

        if let Some((depth, rest)) = bullet_item(trimmed) {
            flush_paragraph(ui, &mut paragraph);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(depth as f32 * 12.0);
                ui.label(
                    egui::RichText::new(if depth == 0 {
                        egui_phosphor::regular::DOT
                    } else {
                        egui_phosphor::regular::DOT_OUTLINE
                    })
                    .color(palette().accent),
                );
                render_inline(ui, rest);
            });
            continue;
        }

        if let Some((depth, marker, rest)) = ordered_item(trimmed) {
            flush_paragraph(ui, &mut paragraph);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(depth as f32 * 12.0);
                ui.label(egui::RichText::new(format!("{marker}.")).color(palette().accent));
                render_inline(ui, rest);
            });
            continue;
        }

        // Párrafo normal: se acumula hasta la siguiente línea en blanco.
        paragraph.push(trimmed.replace("  ", " "));
    }

    if in_code {
        render_code_block(ui, &code);
    }
    flush_paragraph(ui, &mut paragraph);
}

fn bullet_item(line: &str) -> Option<(usize, &str)> {
    let indent = line.chars().take_while(|c| c.is_whitespace()).count();
    let depth = (indent / 2).min(4);
    let rest = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(text) = rest.strip_prefix(marker) {
            return Some((depth, text.trim()));
        }
    }
    None
}

fn ordered_item(line: &str) -> Option<(usize, &str, &str)> {
    let indent = line.chars().take_while(|c| c.is_whitespace()).count();
    let depth = (indent / 2).min(4);
    let rest = line.trim_start();
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let after = &rest[digits..];
    let after = after.strip_prefix(". ")?;
    Some((depth, &rest[..digits], after.trim()))
}

fn render_code_block(ui: &mut egui::Ui, code: &str) {
    let code = code.trim_end_matches('\n');
    if code.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(palette().console_bg)
        .stroke(egui::Stroke::new(1.0, palette().border))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::horizontal()
                .id_salt(("manual-code", code.len(), ui.next_auto_id()))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(code)
                                .monospace()
                                .size(12.0)
                                .color(palette().text),
                        )
                        .selectable(true),
                    );
                });
        });
    ui.add_space(6.0);
}

fn render_table(ui: &mut egui::Ui, lines: &[String]) {
    let is_separator = |line: &str| {
        let inner = line.trim().trim_matches('|');
        !inner.is_empty() && inner.chars().all(|c| matches!(c, '-' | ':' | '|' | ' '))
    };
    egui::Frame::new()
        .fill(palette().card_fill)
        .stroke(egui::Stroke::new(1.0, palette().border))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt((
                    "manual-table",
                    lines.len(),
                    lines.first().map_or(0, |l| l.len()),
                ))
                .show(ui, |ui| {
                    let mut row_index = 0usize;
                    for line in lines {
                        if is_separator(line) {
                            continue;
                        }
                        let cells: Vec<String> = line
                            .trim()
                            .trim_matches('|')
                            .split('|')
                            .map(|cell| cell.trim().replace("**", "").replace('`', ""))
                            .collect();
                        let mut text = cells.join("  |  ");
                        if row_index == 0 {
                            text = text.to_uppercase();
                        }
                        let mut rich = egui::RichText::new(text).monospace().size(11.5);
                        if row_index == 0 {
                            rich = rich.strong().color(palette().text);
                        } else {
                            rich = rich.color(palette().text);
                        }
                        ui.add(egui::Label::new(rich).selectable(true).wrap());
                        row_index += 1;
                    }
                });
        });
    ui.add_space(6.0);
}

/// Renderiza texto con formato inline (`**negrita**`, `` `código` ``,
/// `[enlace](url)`) en un `horizontal_wrapped`.
fn render_inline(ui: &mut egui::Ui, text: &str) {
    for (style, chunk) in parse_inline(text) {
        match style {
            InlineStyle::Plain => {
                ui.label(egui::RichText::new(chunk).size(13.0).color(palette().text));
            }
            InlineStyle::Bold => {
                ui.label(
                    egui::RichText::new(chunk)
                        .size(13.0)
                        .strong()
                        .color(palette().text),
                );
            }
            InlineStyle::Code => {
                ui.label(
                    egui::RichText::new(chunk)
                        .monospace()
                        .size(12.0)
                        .color(palette().accent),
                );
            }
            InlineStyle::Link => {
                ui.label(
                    egui::RichText::new(chunk)
                        .size(13.0)
                        .color(palette().accent)
                        .underline(),
                );
            }
        }
    }
}

fn render_inline_styled(ui: &mut egui::Ui, text: &str, size: f32, strong: bool) {
    for (style, chunk) in parse_inline(text) {
        let mut rich = egui::RichText::new(chunk).size(size);
        rich = match style {
            InlineStyle::Code => rich.monospace().size(size - 1.0).color(palette().accent),
            InlineStyle::Link => rich.color(palette().accent),
            _ => rich.color(palette().text),
        };
        if strong || style == InlineStyle::Bold {
            rich = rich.strong();
        }
        ui.label(rich);
    }
}

fn render_inline_muted(ui: &mut egui::Ui, text: &str) {
    for (_style, chunk) in parse_inline(text) {
        ui.label(
            egui::RichText::new(chunk)
                .size(12.5)
                .italics()
                .color(palette().muted),
        );
    }
}

/// Parser inline tolerante: no falla con marcas sin cerrar.
fn parse_inline(text: &str) -> Vec<(InlineStyle, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let mut plain = String::new();
    let flush = |out: &mut Vec<(InlineStyle, String)>, plain: &mut String| {
        if !plain.is_empty() {
            out.push((InlineStyle::Plain, std::mem::take(plain)));
        }
    };
    while i < chars.len() {
        // **negrita**
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            if let Some(end_rel) = chars[i + 2..].windows(2).position(|w| w == ['*', '*']) {
                flush(&mut out, &mut plain);
                let end = i + 2 + end_rel;
                let content: String = chars[i + 2..end].iter().collect();
                if !content.is_empty() {
                    out.push((InlineStyle::Bold, content));
                }
                i = end + 2;
                continue;
            }
        }
        // `código`
        if chars[i] == '`' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|c| *c == '`') {
                flush(&mut out, &mut plain);
                let end = i + 1 + end_rel;
                let content: String = chars[i + 1..end].iter().collect();
                if !content.is_empty() {
                    out.push((InlineStyle::Code, content));
                }
                i = end + 1;
                continue;
            }
        }
        // [texto](url)
        if chars[i] == '[' {
            if let Some(close_rel) = chars[i + 1..].iter().position(|c| *c == ']') {
                let close = i + 1 + close_rel;
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(paren_rel) = chars[close + 2..].iter().position(|c| *c == ')') {
                        flush(&mut out, &mut plain);
                        let label: String = chars[i + 1..close].iter().collect();
                        if !label.is_empty() {
                            out.push((InlineStyle::Link, label));
                        }
                        i = close + 2 + paren_rel + 1;
                        continue;
                    }
                }
            }
        }
        plain.push(chars[i]);
        i += 1;
    }
    flush(&mut out, &mut plain);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_manual_incluye_los_documentos_del_repositorio() {
        assert!(manual_doc_count() >= 15);
        let contents: Vec<&str> = MANUAL_DOCS.iter().map(|doc| doc.content).collect();
        assert!(contents.iter().any(|c| c.contains("NetLab Workstation")));
        assert!(contents.iter().any(|c| c.contains("Frontend nativo")));
        for doc in MANUAL_DOCS {
            assert!(!doc.title.trim().is_empty());
            assert!(!doc.content.trim().is_empty());
        }
    }

    #[test]
    fn parser_inline_reconoce_negrita_codigo_y_enlaces() {
        let parsed = parse_inline("Usa `cargo test` y **no** falles; ver [guía](docs/README.md).");
        assert!(parsed
            .iter()
            .any(|(s, t)| *s == InlineStyle::Code && t == "cargo test"));
        assert!(parsed
            .iter()
            .any(|(s, t)| *s == InlineStyle::Bold && t == "no"));
        assert!(parsed
            .iter()
            .any(|(s, t)| *s == InlineStyle::Link && t == "guía"));
        let reconstructed: String = parsed.iter().map(|(_, t)| t.as_str()).collect();
        assert!(reconstructed.contains("cargo test"));
        assert!(reconstructed.contains("guía"));
    }

    #[test]
    fn parser_de_listas_reconoce_vinetas_y_numeradas() {
        assert_eq!(bullet_item("  - elemento"), Some((1, "elemento")));
        assert_eq!(bullet_item("texto"), None);
        let (depth, marker, rest) = ordered_item("  12. paso").expect("lista ordenada");
        assert_eq!(depth, 1);
        assert_eq!(marker, "12");
        assert_eq!(rest, "paso");
        assert!(ordered_item("- no es ordenada").is_none());
    }
}
