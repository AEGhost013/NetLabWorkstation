//! Tarjetas y terminología adaptadas al tipo de laboratorio.
//!
//! Centraliza los textos visibles para que el selector de alta y las vistas
//! del espacio de trabajo hablen el mismo idioma según [`LabType`]:
//! alto nivel (equipos comerciales), bajo nivel (primitivas Linux) y
//! realista (plano físico, cables y costos).

use super::{backend_label, kind_label};
use crate::protocol::{LabType, NodeBackend, NodeKind};

/// Contenido de una tarjeta del selector de tipo de laboratorio.
#[derive(Clone, Copy, Debug)]
pub(in crate::native) struct LabTypeCard {
    pub lab_type: LabType,
    pub icon: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub bullets: &'static [&'static str],
}

/// Tarjetas en el orden de presentación del diálogo «Nuevo laboratorio».
pub(in crate::native) const LAB_TYPE_CARDS: [LabTypeCard; 3] = [
    LabTypeCard {
        lab_type: LabType::HighLevel,
        icon: egui_phosphor::regular::DESKTOP,
        title: "Alto nivel",
        summary: "Equipos comerciales, puertos y enlaces simples para prácticas de redes.",
        bullets: &[
            "Router, switch, PC y servidor",
            "Puertos y cables simples",
            "«Bajo el capó» como inspección secundaria",
        ],
    },
    LabTypeCard {
        lab_type: LabType::LowLevel,
        icon: egui_phosphor::regular::TERMINAL_WINDOW,
        title: "Bajo nivel",
        summary: "Primitivas de red Linux sin capa de equipos comerciales.",
        bullets: &[
            "VMs QEMU/KVM y routers netns",
            "Bridges, veth, taps y VLAN",
            "Terminología de sistemas/Linux",
        ],
    },
    LabTypeCard {
        lab_type: LabType::Realistic,
        icon: egui_phosphor::regular::RULER,
        title: "Realista",
        summary: "Laboratorio con plano físico 2D, catálogo de cables y presupuesto.",
        bullets: &[
            "Plano 2D a escala con paredes",
            "Catálogo de cables y longitudes",
            "Lista de materiales y costos",
        ],
    },
];

/// Etiqueta corta del tipo de laboratorio para tarjetas, insignias y estado.
pub(in crate::native) fn lab_type_label(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => "Alto nivel",
        LabType::LowLevel => "Bajo nivel",
        LabType::Realistic => "Realista",
    }
}

/// Icono de la insignia del tipo de laboratorio.
pub(in crate::native) fn lab_type_icon(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => egui_phosphor::regular::DESKTOP,
        LabType::LowLevel => egui_phosphor::regular::TERMINAL_WINDOW,
        LabType::Realistic => egui_phosphor::regular::RULER,
    }
}

/// Capacidades de interfaz asociadas a un tipo de laboratorio.
///
/// Las banderas de herramientas realistas (`realistic_tools`) se calculan aquí para que
/// las vistas puedan activar plano 2D, catálogo de cables y costos sin volver
/// a consultar el tipo en cada punto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::native) struct LabCapabilities {
    /// Muestra la capa de equipos comerciales (router, switch, PC, servidor).
    pub commercial_equipment: bool,
    /// Expone las primitivas Linux directamente (VM QEMU, bridge, veth, VLAN, netns).
    pub raw_primitives: bool,
    /// Habilita plano físico 2D, catálogo de cables y panel de costos.
    pub realistic_tools: bool,
}

/// Calcula las capacidades de interfaz para un tipo de laboratorio.
pub(in crate::native) fn lab_capabilities(lab_type: LabType) -> LabCapabilities {
    LabCapabilities {
        commercial_equipment: matches!(lab_type, LabType::HighLevel | LabType::Realistic),
        raw_primitives: matches!(lab_type, LabType::LowLevel),
        realistic_tools: matches!(lab_type, LabType::Realistic),
    }
}

/// Título de la sección de nodos en explorador e inspector.
pub(in crate::native) fn nodes_heading(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => "EQUIPOS",
        LabType::LowLevel => "RECURSOS LINUX",
        LabType::Realistic => "EQUIPOS",
    }
}

/// Título sin mayúsculas de la sección de nodos.
pub(in crate::native) fn nodes_title(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => "Equipos",
        LabType::LowLevel => "Recursos de red",
        LabType::Realistic => "Equipos",
    }
}

/// Título de la sección de enlaces en explorador e inspector.
pub(in crate::native) fn links_heading(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => "ENLACES",
        LabType::LowLevel => "VETH Y ENLACES",
        LabType::Realistic => "ENLACES",
    }
}

/// Acción y etiqueta para crear un nodo.
pub(in crate::native) fn new_node_action(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel | LabType::Realistic => "Nuevo equipo",
        LabType::LowLevel => "Nuevo recurso",
    }
}

/// Título del diálogo de alta de nodo.
pub(in crate::native) fn new_node_dialog_title(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel | LabType::Realistic => "Nuevo equipo",
        LabType::LowLevel => "Nuevo recurso de red",
    }
}

/// Nombre de los puertos del nodo según el tipo.
pub(in crate::native) fn ports_label(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::LowLevel => "Interfaces",
        LabType::HighLevel | LabType::Realistic => "Puertos",
    }
}

/// Título del enlace seleccionado en el inspector.
pub(in crate::native) fn cable_heading(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::LowLevel => "Enlace / veth",
        LabType::HighLevel | LabType::Realistic => "Cable lógico",
    }
}

/// Etiqueta corta del nodo: en bajo nivel habla de la implementación real.
pub(in crate::native) fn node_type_label(
    lab_type: LabType,
    kind: NodeKind,
    backend: NodeBackend,
) -> &'static str {
    match lab_type {
        LabType::LowLevel => backend_label(backend),
        LabType::HighLevel | LabType::Realistic => kind_label(kind),
    }
}

/// Texto de la línea secundaria de un nodo en lienzo, explorador e inspector.
pub(in crate::native) fn node_subtitle(
    lab_type: LabType,
    kind: NodeKind,
    backend: NodeBackend,
) -> String {
    match lab_type {
        LabType::LowLevel => backend_label(backend).to_string(),
        LabType::HighLevel | LabType::Realistic => {
            format!("{} · {}", kind_label(kind), backend_label(backend))
        }
    }
}

/// Título de la vista de topología según el tipo.
pub(in crate::native) fn topology_heading(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::HighLevel => "Topología lógica",
        LabType::LowLevel => "VMs, bridges, netns y enlaces",
        LabType::Realistic => "Topología lógica",
    }
}

/// Texto de ayuda sobre el lienzo lógico.
pub(in crate::native) fn canvas_hint(lab_type: LabType) -> &'static str {
    match lab_type {
        LabType::LowLevel => {
            "Arrastra VMs, bridges y netns · Ctrl+arrastrar para conectar · clic en dos interfaces · rueda para zoom"
        }
        LabType::HighLevel | LabType::Realistic => {
            "Arrastra equipos · Ctrl+arrastrar para conectar · clic en dos puertos · rueda para zoom"
        }
    }
}

/// Leyenda del lienzo: icono de [`NodeKind`], texto y tipo asociado.
pub(in crate::native) fn legend_labels(lab_type: LabType) -> [&'static str; 4] {
    match lab_type {
        LabType::LowLevel => ["VM QEMU", "Bridge Linux", "Netns Linux", "Uplink"],
        LabType::HighLevel | LabType::Realistic => {
            ["Equipo", "Switch/Bridge", "Router", "Internet"]
        }
    }
}

/// Aviso de capacidades activas en el tipo de laboratorio realista.
pub(in crate::native) fn realistic_tools_notice() -> &'static str {
    "Modo realista: plano 2D a escala, catálogo de cables y presupuesto en la pestaña «Presupuesto»."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hay_una_tarjeta_por_cada_tipo_en_orden() {
        assert_eq!(LAB_TYPE_CARDS.map(|card| card.lab_type), LabType::ALL);
        assert_eq!(
            LAB_TYPE_CARDS.map(|card| card.title),
            ["Alto nivel", "Bajo nivel", "Realista"]
        );
        for card in LAB_TYPE_CARDS {
            assert!(!card.summary.trim().is_empty());
            assert!(card.bullets.len() >= 3);
            assert!(!card.icon.is_empty());
            assert_eq!(card.title, lab_type_label(card.lab_type));
        }
    }

    #[test]
    fn capacidades_y_terminologia_por_tipo() {
        let high = lab_capabilities(LabType::HighLevel);
        assert!(high.commercial_equipment);
        assert!(!high.raw_primitives);
        assert!(!high.realistic_tools);

        let low = lab_capabilities(LabType::LowLevel);
        assert!(!low.commercial_equipment);
        assert!(low.raw_primitives);
        assert!(!low.realistic_tools);

        let realistic = lab_capabilities(LabType::Realistic);
        assert!(realistic.commercial_equipment);
        assert!(!realistic.raw_primitives);
        assert!(realistic.realistic_tools);

        assert_eq!(nodes_heading(LabType::HighLevel), "EQUIPOS");
        assert_eq!(links_heading(LabType::LowLevel), "VETH Y ENLACES");
        assert_eq!(ports_label(LabType::HighLevel), "Puertos");
        assert_eq!(ports_label(LabType::LowLevel), "Interfaces");
        assert_eq!(
            node_type_label(LabType::LowLevel, NodeKind::Router, NodeBackend::Netns),
            "Netns Linux"
        );
        assert_eq!(
            node_type_label(LabType::HighLevel, NodeKind::Router, NodeBackend::Netns),
            "Router"
        );
        assert_eq!(
            node_subtitle(LabType::LowLevel, NodeKind::Equipment, NodeBackend::Vm),
            "VM QEMU/KVM"
        );
        assert!(
            node_subtitle(LabType::Realistic, NodeKind::Switch, NodeBackend::Bridge)
                .contains("Switch")
        );
        assert_eq!(legend_labels(LabType::LowLevel)[0], "VM QEMU");
        assert_eq!(legend_labels(LabType::HighLevel)[0], "Equipo");
        assert!(realistic_tools_notice().contains("plano 2D"));
    }
}
