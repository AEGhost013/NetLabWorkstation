//! Comprobaciones previas del entorno (`preflight` y `GET /api/preflight`).
//!
//! Verifica que estén las capacidades que necesita la app: `unshare` con user
//! namespaces, L2 aislado (bridge/veth/VLAN), netns anidado y `nsenter` para
//! routers netns, KVM, TAP/TUN, QEMU, qemu-img, xorriso (opcional), módulos del
//! kernel e `ip`. No modifica el sistema.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

/// Resultado de una comprobación individual.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    /// Nombre legible de la comprobación.
    pub name: String,
    /// Si la comprobación pasó.
    pub ok: bool,
    /// Detalle para el usuario (versión detectada o qué falta).
    pub detail: String,
    /// Si es imprescindible para usar la aplicación.
    pub required: bool,
}

/// Ejecuta un comando y devuelve `(éxito, stdout o stderr)` sin fallar si no existe.
fn cmd(program: &str, args: &[&str]) -> (bool, String) {
    match Command::new(program).args(args).output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                text = String::from_utf8_lossy(&out.stderr).trim().to_string();
            }
            (out.status.success(), text)
        }
        Err(err) => (false, err.to_string()),
    }
}

/// Primera línea no vacía de la salida de un comando.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").trim().to_string()
}

/// Versión del kernel en ejecución (`uname -r`).
fn kernel_version() -> String {
    cmd("uname", &["-r"]).1
}

/// Ejecuta todas las comprobaciones del entorno y devuelve sus resultados.
pub fn run_checks() -> Vec<Check> {
    let mut checks = Vec::new();

    let unshare = cmd("unshare", &["--version"]);
    checks.push(Check {
        name: "unshare".into(),
        ok: unshare.0,
        detail: if unshare.0 {
            first_line(&unshare.1)
        } else {
            "util-linux no disponible".into()
        },
        required: true,
    });

    let userns = cmd("unshare", &["-Ur", "true"]);
    checks.push(Check {
        name: "User namespaces".into(),
        ok: userns.0,
        detail: if userns.0 {
            "unshare -Ur funciona".into()
        } else {
            userns.1
        },
        required: true,
    });

    let l2_script = "ip link add br0 type bridge && \
        ip link add v0 type veth peer name v1 && \
        ip link add link v0 name v0.10 type vlan id 10";
    let l2 = cmd("unshare", &["-Urnm", "sh", "-c", l2_script]);
    checks.push(Check {
        name: "L2 aislado (bridge + veth + VLAN)".into(),
        ok: l2.0,
        detail: if l2.0 {
            "bridge, veth y VLAN 802.1Q creados dentro del netns".into()
        } else {
            l2.1
        },
        required: true,
    });

    let nested = cmd("unshare", &["-Urnm", "unshare", "-n", "true"]);
    checks.push(Check {
        name: "Netns anidado (router netns)".into(),
        ok: nested.0,
        detail: if nested.0 {
            "unshare -n funciona dentro del netns del laboratorio".into()
        } else {
            nested.1
        },
        required: true,
    });

    let nsenter = cmd("nsenter", &["--version"]);
    checks.push(Check {
        name: "nsenter".into(),
        ok: nsenter.0,
        detail: if nsenter.0 {
            first_line(&nsenter.1)
        } else {
            "nsenter no encontrado (necesario para routers netns y plugins)".into()
        },
        required: true,
    });

    let kvm = Path::new("/dev/kvm");
    let kvm_ok = kvm.exists()
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(kvm)
            .is_ok();
    checks.push(Check {
        name: "KVM".into(),
        ok: kvm_ok,
        detail: if kvm_ok {
            "/dev/kvm accesible (QEMU con aceleración)".into()
        } else {
            "/dev/kvm no accesible; las VMs usarán TCG (lento)".into()
        },
        required: false,
    });

    let tun = Path::new("/dev/net/tun").exists();
    checks.push(Check {
        name: "TAP/TUN".into(),
        ok: tun,
        detail: if tun {
            "/dev/net/tun disponible".into()
        } else {
            "falta /dev/net/tun".into()
        },
        required: true,
    });

    let qemu = cmd("qemu-system-x86_64", &["--version"]);
    checks.push(Check {
        name: "QEMU".into(),
        ok: qemu.0,
        detail: if qemu.0 {
            first_line(&qemu.1)
        } else {
            "qemu-system-x86_64 no encontrado".into()
        },
        required: true,
    });

    let qemu_img = cmd("qemu-img", &["--version"]);
    checks.push(Check {
        name: "qemu-img".into(),
        ok: qemu_img.0,
        detail: if qemu_img.0 {
            first_line(&qemu_img.1)
        } else {
            "qemu-img no encontrado".into()
        },
        required: true,
    });

    let xorriso = cmd("xorriso", &["-version"]);
    checks.push(Check {
        name: "xorriso".into(),
        ok: xorriso.0,
        detail: if xorriso.0 {
            first_line(&xorriso.1)
        } else {
            "no instalado: cloud-init no podrá generar su seed ISO".into()
        },
        required: false,
    });

    let kernel = kernel_version();
    let modules_ok = Path::new(&format!("/lib/modules/{kernel}")).exists();
    checks.push(Check {
        name: "Módulos del kernel".into(),
        ok: modules_ok,
        detail: if modules_ok {
            format!("módulos presentes para {kernel}")
        } else {
            format!(
                "no hay módulos para el kernel en ejecución ({kernel}); reinicia o instala linux-cachyos"
            )
        },
        required: true,
    });

    let ip = cmd("ip", &["-V"]);
    checks.push(Check {
        name: "iproute2".into(),
        ok: ip.0,
        detail: if ip.0 { first_line(&ip.1) } else { ip.1 },
        required: true,
    });

    checks
}

/// `true` si todas las comprobaciones marcadas como obligatorias pasaron.
pub fn all_required_ok(checks: &[Check]) -> bool {
    checks.iter().filter(|c| c.required).all(|c| c.ok)
}
