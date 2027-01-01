---
name: egui-ux-design
description: >
  Guía de UX, diseño visual, ergonomía y buenas prácticas de interfaz para aplicaciones
  en Rust con egui y eframe. Úsala al crear vistas, paneles, formularios, modales,
  sistemas de temas/estilos, mejorar la usabilidad o auditar problemas de layout,
  accesibilidad y modo inmediato en egui.
compatibility: opencode
metadata:
  domain: ux-ui
  framework: rust-egui
---

# UX y Diseño de Interfaces en Rust (`egui`)

## 1. Inspección previa obligatoria
Antes de escribir o modificar código de interfaz:
1. Revisa `Cargo.toml` para confirmar la versión exacta de `egui` / `eframe` y crates auxiliares (`egui_extras`, `egui_dock`, etc.). Adapta las APIs a esa versión (por ejemplo, `eframe::App::ui` + `logic` en `egui` 0.34+ frente a `update` en versiones anteriores, o `corner_radius` vs `rounding`).
2. Busca si el proyecto ya tiene un módulo de tema, paleta o tokens de diseño (`theme.rs`, `style.rs`, `Visuals`). Respétalo y extiéndelo; nunca disperses colores ni márgenes mágicos por las vistas.
3. Consulta `references/egui-patterns.md` cuando necesites patrones concretos de código para tokens, estados o contenedores.

## 2. Reglas de Diseño Visual y Jerarquía
- **Tokens centralizados**: Define colores semánticos (`primary`, `surface`, `muted`, `success`, `warning`, `danger`), escala de espaciado (4 / 8 / 12 / 16 / 24 px) y radios en un único lugar aplicado sobre `egui::Style` y `egui::Visuals`.
- **Soporte Light y Dark real**: No asumas solo modo oscuro o solo claro; prueba o deriva los colores desde `ctx.style().visuals.dark_mode` o paletas explícitas para ambos temas, manteniendo contraste suficiente (objetivo WCAG AA >= 4.5:1 en texto).
- **Jerarquía tipográfica y visual**: Usa `heading`, `body`, `small` y `monospace` de forma intencional. Prefiere agrupar con espaciado y contenedores sutiles (`egui::Frame`) en lugar de abusar de `ui.separator()`.
- **Densidad respirable**: Configura `item_spacing`, `window_margin` y `button_padding` consistentes. Asegura áreas clicables cómodas (`interact_size` mínimo ~24–28 px de alto para controles principales).

## 3. Reglas de UX para Modo Inmediato (`egui`)
- **Cero jitter de layout**:
  - Usa fuentes monoespaciadas o anchos reservados para contadores, porcentajes, coordenadas o timers que cambian por frame.
  - Alinea formularios con `egui::Grid` (etiqueta a la izquierda, control alineado a la derecha) y usa `egui::Sides` para barras de título o cabeceras izquierda/derecha.
  - Configura `auto_shrink([false, false])` o anchos mínimos/máximos claros en `ScrollArea` y `SidePanel` cuando un contenido dinámico provoque saltos visuales.
- **Identificadores estables**: Envuelve cualquier widget generado dentro de bucles, listas o componentes reutilizables con `ui.push_id(unique_key, |ui| { ... })` para evitar colisiones de foco, scroll o estado de colapsables.
- **Presupuesto de frame y rendimiento**:
  - Nunca hagas I/O, parsing pesado ni llamadas bloqueantes dentro del bucle de renderizado.
  - No llames a `ctx.request_repaint()` de forma incondicional en cada frame si no hay animación activa; usa repaint bajo demanda o `request_repaint_after(...)` para no disparar el uso de CPU/GPU.

## 4. Ergonomía, Estados y Retroalimentación
Todo flujo o pantalla debe contemplar explícitamente sus estados:
- **Estado vacío (Empty state)**: Nunca dejes un panel o tabla en blanco; muestra un mensaje claro explicando qué falta y una acción primaria para empezar.
- **Estado de carga / progreso**: Para tareas largas, muestra indicador de progreso o `Spinner`, mantén la UI responsiva y ofrece cancelación si aplica.
- **Estado de error y validación**: Muestra errores cerca del campo afectado (borde/texto semántico de error) y con lenguaje accionable (qué pasó y cómo solucionarlo).
- **Controles deshabilitados con explicación**: Al usar `ui.add_enabled(cond, widget)`, encadena `.on_disabled_hover_text("Motivo por el que no está disponible")`.
- **Acciones destructivas seguras**: Protege borrados o acciones irreversibles con `egui::Modal` de confirmación, botón secundario de cancelar claro y verbo específico en el botón de acción (ej. *"Eliminar proyecto"*, no *"Aceptar"*).
- **Un solo foco de acción primaria**: En diálogos y formularios, destaca solo una acción principal; el resto deben ser botones secundarios o sin relleno fuerte (`Button::new(...).frame(false)` para terciarias).

## 5. Teclado y Accesibilidad (`AccessKit`)
- Garantiza navegación completa por teclado: orden lógico de `Tab`, `Enter` para confirmar formularios simples y `Escape` para cerrar `Modal` o `Popup`.
- Gestiona el foco inicial al abrir un modal o modo de búsqueda con `response.request_focus()` / `memory_mut`.
- Todo botón solo con icono (ej. `"×"`, `"⚙"`, `"🗑"`) debe tener `.on_hover_text("Descripción clara")` y respetar etiquetas descriptivas para lectores de pantalla (`AccessKit`).

## 6. Criterios de Verificación
Después de implementar o modificar la UI:
1. Ejecuta `cargo check` y `cargo clippy --all-targets`.
2. Si el proyecto usa `egui_kittest` o tests de snapshot/interacción, ejecútalos o añade pruebas para los flujos críticos.
3. Revisa la lista mental de UX antes de dar por cerrada la tarea:
   - ¿Hay colores o tamaños hardcoded fuera del tema?
   - ¿Los bucles usan `push_id`?
   - ¿Hay botones deshabilitados sin explicación o acciones destructivas sin confirmación?
   - ¿Se manejan estados vacíos, de carga y de error?
