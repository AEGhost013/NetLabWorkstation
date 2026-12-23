//! Cálculos puros de la topología lógica.
//!
//! Funciones deterministas sin efectos sobre red, procesos ni archivos: sirven
//! para construir puertos, ids de cable, nombres de veth/bridge auxiliar y
//! posiciones por defecto. Se prueban de forma aislada en `tests.rs`.

use super::fnv1a;
use crate::protocol::*;

/// Extrae el índice `N` de un id de puerto `nicN` (o 0 si no aplica).
pub(super) fn idx_nic_index(port_id: &str) -> Option<usize> {
    port_id.strip_prefix("nic")?.parse::<usize>().ok()
}

/// Etiqueta 1-based para mostrar la NIC `nicN` como `N+1`.
pub(super) fn idx_nic_label(port_id: &str) -> usize {
    idx_nic_index(port_id).map(|n| n + 1).unwrap_or(1)
}

/// Genera `count` puertos lógicos; con `nic_based` se numeran como `nicN`,
/// si no como `p1..pN`. Los puertos de VM llevan `nic = Some(i)`.
pub(super) fn logical_ports(count: u32, nic_based: bool) -> Vec<LogicalPort> {
    (0..count)
        .map(|i| {
            let (id, name, nic) = if nic_based {
                (
                    format!("nic{i}"),
                    format!("NIC {}", i + 1),
                    Some(i as usize),
                )
            } else {
                (format!("p{}", i + 1), format!("Puerto {}", i + 1), None)
            };
            LogicalPort {
                id,
                name,
                nic,
                ifname: None,
                ipv4: None,
                ..Default::default()
            }
        })
        .collect()
}

/// Nombres deterministas (máx. 15 chars) para un par veth identificado por
/// `id` y `prefix`.
pub(super) fn veth_names_for(id: &str, prefix: &str) -> (String, String) {
    let a = fnv1a(format!("{prefix}:{id}:a").as_bytes());
    let b = fnv1a(format!("{prefix}:{id}:b").as_bytes());
    (
        format!("nl{prefix}{:06x}", a % 0x1000000),
        format!("nl{prefix}{:06x}", b % 0x1000000),
    )
}

/// Id de cable determinista para un par de extremos.
pub(super) fn cable_id_for(a: &CableEndpoint, b: &CableEndpoint) -> String {
    let key = format!("{}:{}|{}:{}", a.node, a.port, b.node, b.port);
    format!("c{:08x}", fnv1a(key.as_bytes()))
}

/// Nombre determinista de un bridge auxiliar a partir de una clave.
pub(super) fn aux_bridge_for(seed: &str) -> String {
    format!("nlaux{:08x}", fnv1a(seed.as_bytes()))
}

/// Orden de normalización de backends al conectar un cable.
pub(super) fn backend_rank(backend: NodeBackend) -> u8 {
    match backend {
        NodeBackend::Vm => 0,
        NodeBackend::Bridge => 1,
        NodeBackend::Netns => 2,
        NodeBackend::Uplink => 3,
    }
}

/// `true` si el puerto indicado representa «auto»/vacío y debe resolverse al
/// primer puerto libre del nodo.
pub(super) fn is_auto_port(port: &str) -> bool {
    port.is_empty() || port == "auto" || port == "new"
}

/// Posición automática para el nodo número `index` en el lienzo lógico.
pub(super) fn auto_pos_for(index: usize) -> (f64, f64) {
    let col = index % 4;
    let row = index / 4;
    (130.0 + col as f64 * 185.0, 120.0 + row as f64 * 150.0)
}
