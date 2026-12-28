//! Ayuda contextual: descripciones breves para la barra de estado y modo
//! «¿Qué es esto?».
//!
//! El estado del modo y el último aviso de hover se guardan en la memoria
//! temporal de `egui` para que también los helpers libres de botones (Ribbon,
//! cabecera, menús contextuales) puedan registrar su ayuda sin duplicar estado.
//! El campo `NativeApp::status_hint` se limpia al inicio de cada frame y se
//! rellena al final con el último aviso registrado.

use crate::protocol::CableMedium;
use eframe::egui;

/// Texto explicativo que se muestra en la ventana flotante del modo ayuda.
#[derive(Clone, Debug, Default)]
pub(in crate::native) struct HelpPopup {
    pub title: String,
    pub short: String,
    pub details: String,
}

#[derive(Clone, Default)]
struct HelpState {
    frame: u64,
    hint: Option<(u64, String)>,
    mode: bool,
    popup: Option<HelpPopup>,
}

fn with_state<R>(ctx: &egui::Context, f: impl FnOnce(&mut HelpState) -> R) -> R {
    ctx.data_mut(|data| {
        let key = egui::Id::unique("netlab-native-help-state");
        let state = data.get_temp_mut_or_default::<HelpState>(key);
        f(state)
    })
}

/// Avanza el contador de frames para descartar avisos de hover antiguos.
pub(in crate::native) fn begin_frame(ctx: &egui::Context) {
    with_state(ctx, |state| {
        state.frame = state.frame.wrapping_add(1);
        if let Some((frame, _)) = &state.hint {
            if *frame + 2 < state.frame {
                state.hint = None;
            }
        }
    });
}

/// Sincroniza el modo «¿Qué es esto?» con el estado de la aplicación.
pub(in crate::native) fn sync_mode(ctx: &egui::Context, mode: bool) {
    with_state(ctx, |state| state.mode = mode);
}

/// `true` si el modo «¿Qué es esto?» está activo.
pub(in crate::native) fn is_mode(ctx: &egui::Context) -> bool {
    with_state(ctx, |state| state.mode)
}

/// Último aviso de hover vigente (acepta el del frame actual o el anterior,
/// porque la barra de estado se dibuja antes que algunos paneles).
pub(in crate::native) fn latest_hint(ctx: &egui::Context) -> Option<String> {
    with_state(ctx, |state| {
        let (frame, text) = state.hint.as_ref()?;
        if frame.wrapping_add(2) >= state.frame {
            Some(text.clone())
        } else {
            None
        }
    })
}

/// Recoge la ventana explicativa generada al hacer clic en modo ayuda.
pub(in crate::native) fn take_popup(ctx: &egui::Context) -> Option<HelpPopup> {
    with_state(ctx, |state| {
        let popup = state.popup.take();
        if popup.is_some() {
            state.mode = false;
        }
        popup
    })
}

/// Activa manualmente el popup de ayuda y desactiva el modo (para clics en
/// superficies que no son botones estándar, como el lienzo).
pub(in crate::native) fn trigger(ctx: &egui::Context, title: &str, short: &str, details: &str) {
    with_state(ctx, |state| {
        state.popup = Some(HelpPopup {
            title: title.to_string(),
            short: short.to_string(),
            details: details.to_string(),
        });
        state.mode = false;
    });
}

/// Registra la ayuda de un control: actualiza el aviso de hover y, si el modo
/// «¿Qué es esto?» está activo y el control fue pulsado, intercepta el clic
/// guardando la ventana explicativa. Devuelve `true` si interceptó el clic.
pub(in crate::native) fn register(
    ui: &egui::Ui,
    response: &egui::Response,
    title: &str,
    short: &str,
    details: &str,
) -> bool {
    let ctx = ui.ctx();
    let mode = with_state(ctx, |state| {
        if response.hovered() {
            state.hint = Some((state.frame, short.to_string()));
        }
        state.mode
    });
    if mode && response.clicked() {
        with_state(ctx, |state| {
            state.popup = Some(HelpPopup {
                title: title.to_string(),
                short: short.to_string(),
                details: details.to_string(),
            });
            state.mode = false;
        });
        return true;
    }
    false
}

/// Registra solo el aviso breve de hover (sin intercepción).
pub(in crate::native) fn note(ui: &egui::Ui, response: &egui::Response, short: &str) {
    if response.hovered() {
        with_state(ui.ctx(), |state| {
            state.hint = Some((state.frame, short.to_string()));
        });
    }
}

/// Botón `(i)` junto a un tipo de cable para abrir su ficha técnica.
pub(in crate::native) fn cable_info_button(ui: &mut egui::Ui, medium: CableMedium) -> bool {
    let short = format!(
        "Ver ficha técnica de {} (simulador y vida real)",
        crate::realistic::cable_spec(medium).label
    );
    let response = ui
        .small_button(egui_phosphor::regular::INFO)
        .on_hover_text(&short);
    note(ui, &response, &short);
    if register(ui, &response, "Ficha técnica del cable", &short, &short) {
        false
    } else {
        response.clicked()
    }
}

/// Ayuda completa para controles estándar de `egui`: registra hover y devuelve
/// `clicked()` solo si el clic no fue interceptado por el modo ayuda.
pub(in crate::native) fn clicked(
    ui: &egui::Ui,
    response: &egui::Response,
    title: &str,
    short: &str,
    details: &str,
) -> bool {
    if register(ui, response, title, short, details) {
        false
    } else {
        response.clicked()
    }
}

/// Explicación ampliada de acciones frecuentes; si no hay ficha específica se
/// reutiliza el texto breve del tooltip.
pub(in crate::native) fn detail_for(title: &str, short: &str) -> String {
    let detail = match title {
        "Nuevo lab" | "Nuevo laboratorio" => {
            "Crea un laboratorio aislado con el nombre y el tipo elegidos. El supervisor lo arranca dentro de su propio netns y lo guarda en <home>/labs."
        }
        "Importar" => {
            "Abre el explorador de Recursos para importar una topología JSON existente o subir ISOs, discos qcow2 y otros archivos a la biblioteca."
        }
        "Exportar" | "Exportar lab" => {
            "Guarda la topología del laboratorio activo como JSON en la biblioteca de recursos para reutilizarla o compartirla."
        }
        "Nueva VM" => {
            "Abre el formulario de creación de una VM QEMU/KVM con memoria, vCPU, disco qcow2, ISO y NICs conectadas a bridges del laboratorio."
        }
        "Nuevo equipo" | "Nuevo recurso" => {
            "Añade un nodo lógico al laboratorio (equipo comercial, VM QEMU, bridge o router netns según el tipo de laboratorio)."
        }
        "Nuevo bridge" | "Bridge" => {
            "Crea un bridge L2 dentro del netns del laboratorio para conectar interfaces y VMs."
        }
        "Nuevo veth" | "veth" => {
            "Crea un par de interfaces veth dentro del netns del laboratorio para enlazar dos puntos de la topología."
        }
        "Nueva VLAN" | "VLAN" => {
            "Crea una subinterfaz VLAN 802.1Q sobre una interfaz existente del laboratorio."
        }
        "Conectar puerto" | "Conectar interfaz" => {
            "Activa el modo de cableado: haz clic en un puerto o interfaz del lienzo y después en el otro extremo para crear el cable."
        }
        "Centrar cámara" => {
            "Restablece el zoom al 100 % y el desplazamiento del lienzo al origen para volver a ver toda la topología."
        }
        "Iniciar todas" => {
            "Arranca todas las VMs del laboratorio en marcha usando QEMU/KVM; equivale a pulsar F5."
        }
        "Detener todas" => {
            "Detiene todas las VMs del laboratorio de forma ordenada; equivale a pulsar Shift+F5."
        }
        "Bajo el capó" => {
            "Muestra la inspección técnica del laboratorio: bridges, taps, veth, VLAN y VMs reales dentro del netns."
        }
        "Terminal" => {
            "Abre el cajón inferior en la pestaña Terminal con un shell dentro del laboratorio o del host (con confirmación)."
        }
        "Auditoría" => {
            "Muestra el registro de eventos y acciones ejecutadas sobre el laboratorio activo."
        }
        "Plugins" => {
            "Abre el gestor de plugins de integración disponibles y sus ejecuciones."
        }
        "Recursos" => {
            "Abre el explorador de la biblioteca local: ISOs, discos qcow2, topologías JSON y presupuestos."
        }
        "¿Qué es esto?" => {
            "Activa el modo de ayuda interactiva: el cursor cambia a interrogación y el siguiente clic sobre un control con ayuda muestra su explicación sin ejecutar su acción. Pulsa Esc para salir."
        }
        "Manual de usuario" => {
            "Abre el manual integrado con el README y la documentación técnica del proyecto, navegable desde un índice lateral."
        }
        "Atajos de teclado" => {
            "Muestra el listado completo de atajos globales: documentos, paneles, zoom, ejecución de VMs y edición."
        }
        "Acerca de NetLab Workstation" => {
            "Muestra la versión, el motor de interfaz y el propósito de NetLab Workstation."
        }
        _ => "",
    };
    if detail.is_empty() {
        short.to_string()
    } else {
        format!("{short}\n\n{detail}")
    }
}

/// Abre la ventana flotante explicativa si el modo ayuda registró un clic.
pub(in crate::native) fn show_popup_window(ctx: &egui::Context, popup: &mut Option<HelpPopup>) {
    let Some(current) = popup.clone() else {
        return;
    };
    let mut open = true;
    egui::Window::new(format!("¿Qué es esto? · {}", current.title))
        .movable(true)
        .collapsible(false)
        .resizable(true)
        .default_width(420.0)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.strong(&current.title);
            ui.add_space(4.0);
            ui.label(&current.short);
            if current.details.trim() != current.short.trim() && !current.details.is_empty() {
                ui.separator();
                ui.label(&current.details);
            }
        });
    if !open {
        *popup = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_fichas_ampliadas_no_quedan_vacias() {
        let short = "Crear un laboratorio nuevo (Ctrl+N)";
        let detail = detail_for("Nuevo lab", short);
        assert!(detail.contains(short));
        assert!(detail.contains("netns"));
        assert_eq!(detail_for("Acción desconocida", short), short);
    }

    #[test]
    fn ayuda_recuerda_el_estado_entre_frames() {
        let ctx = egui::Context::default();
        begin_frame(&ctx);
        sync_mode(&ctx, true);
        assert!(is_mode(&ctx));
        let mut popup = None;
        show_popup_window(&ctx, &mut popup);
        assert!(popup.is_none());
    }

    #[test]
    fn trigger_abre_popup_y_desactiva_el_modo() {
        let ctx = egui::Context::default();
        begin_frame(&ctx);
        sync_mode(&ctx, true);
        trigger(
            &ctx,
            "Lienzo de topología",
            "Área interactiva de la topología",
            "Explicación detallada del lienzo.",
        );
        assert!(!is_mode(&ctx));
        let popup = take_popup(&ctx).expect("popup de ayuda");
        assert_eq!(popup.title, "Lienzo de topología");
        assert_eq!(popup.details, "Explicación detallada del lienzo.");
        assert!(take_popup(&ctx).is_none());
    }
}
