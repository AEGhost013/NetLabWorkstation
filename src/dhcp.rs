//! Cliente DHCPv4 mínimo para el router netns del uplink.
//!
//! Se ejecuta dentro del netns del router (el supervisor lo lanza con
//! `nsenter -t <pid> -n`) y configura la interfaz WAN mediante `ip`. No toca
//! archivos del host ni `/etc/resolv.conf`; el DNS recibido se registra en el
//! log del proceso. Implementa DISCOVER/OFFER/REQUEST/ACK y renovación básica.

use crate::validate::validate_ifname;
use anyhow::{anyhow, bail, Context, Result};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::fd::AsRawFd;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAGIC_COOKIE: [u8; 4] = [99, 130, 83, 99];
const DHCP_MAGIC_OFFSET: usize = 236;
const DHCP_OPTIONS_OFFSET: usize = 240;
const DHCP_DISCOVER: u8 = 1;
const DHCP_OFFER: u8 = 2;
const DHCP_REQUEST: u8 = 3;
const DHCP_ACK: u8 = 5;
const DHCP_NAK: u8 = 6;

/// Concesión DHCP aplicada a la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lease {
    ip: Ipv4Addr,
    prefix: u8,
    router: Option<Ipv4Addr>,
    dns: Vec<Ipv4Addr>,
    lease_secs: u32,
    server_id: Option<Ipv4Addr>,
}

/// Mensaje DHCP parseado de una respuesta del servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DhcpReply {
    msg_type: u8,
    yiaddr: Ipv4Addr,
    server_id: Option<Ipv4Addr>,
    subnet_mask: Option<Ipv4Addr>,
    router: Option<Ipv4Addr>,
    dns: Vec<Ipv4Addr>,
    lease_secs: Option<u32>,
}

/// Punto de entrada del subcomando oculto `dhcp-client`.
///
/// Se ejecuta dentro del netns del router. Configura `iface` con la concesión
/// obtenida y permanece vivo renovándola hasta que el supervisor lo mata.
pub fn run(iface: &str) -> Result<()> {
    validate_ifname(iface)?;
    let mac = read_mac(iface)?;
    let sock = bind_socket(iface)?;
    let mut xid = initial_xid();
    loop {
        match acquire_lease(&sock, &mac, xid) {
            Ok(lease) => {
                apply_lease(iface, &lease)?;
                println!(
                    "dhcp-client: {iface} -> {}/{} gw {:?} dns {:?} lease {}s",
                    lease.ip,
                    lease.prefix,
                    lease.router.map(|r| r.to_string()),
                    lease.dns.iter().map(|d| d.to_string()).collect::<Vec<_>>(),
                    lease.lease_secs
                );
                let renew = Duration::from_secs((lease.lease_secs / 2).max(5) as u64);
                loop {
                    thread::sleep(renew);
                    xid = xid.wrapping_add(1);
                    match renew_lease(&sock, &mac, xid, &lease) {
                        Ok(new_lease) => {
                            if let Err(err) = apply_lease(iface, &new_lease) {
                                eprintln!("dhcp-client: no se pudo aplicar renovación: {err}");
                                break;
                            }
                            println!(
                                "dhcp-client: renovada {}/{} lease {}s",
                                new_lease.ip, new_lease.prefix, new_lease.lease_secs
                            );
                        }
                        Err(err) => {
                            eprintln!("dhcp-client: renovación fallida: {err}");
                            break;
                        }
                    }
                }
            }
            Err(err) => {
                eprintln!("dhcp-client: sin concesión en {iface}: {err}");
                thread::sleep(Duration::from_secs(2));
                xid = xid.wrapping_add(1);
            }
        }
    }
}

fn initial_xid() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos ^ (std::process::id() << 8) ^ 0x4e4c_0001).max(1)
}

fn read_mac(iface: &str) -> Result<[u8; 6]> {
    let out = Command::new("ip")
        .args(["-o", "link", "show", "dev", iface])
        .output()
        .context("leyendo la MAC de la interfaz del uplink")?;
    if !out.status.success() {
        bail!(
            "no se pudo leer la MAC de {iface}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mac = text
        .split_whitespace()
        .skip_while(|tok| *tok != "link/ether")
        .nth(1)
        .ok_or_else(|| anyhow!("la interfaz {iface} no tiene MAC ethernet"))?;
    parse_mac(mac)
}

fn parse_mac(raw: &str) -> Result<[u8; 6]> {
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 6 {
        bail!("MAC inválida: {raw}");
    }
    let mut mac = [0u8; 6];
    for (i, part) in parts.iter().enumerate() {
        mac[i] = u8::from_str_radix(part, 16).with_context(|| format!("MAC inválida: {raw}"))?;
    }
    Ok(mac)
}

fn bind_socket(iface: &str) -> Result<UdpSocket> {
    let sock = UdpSocket::bind(("0.0.0.0", 68))
        .with_context(|| format!("no se pudo abrir UDP :68 para el cliente DHCP en {iface}"))?;
    let fd = sock.as_raw_fd();
    unsafe {
        setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1)?;
        setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_BROADCAST, 1)?;
        let mut bytes = iface.as_bytes().to_vec();
        bytes.push(0);
        let rc = libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            bytes.as_ptr() as *const libc::c_void,
            bytes.len() as libc::socklen_t,
        );
        if rc != 0 {
            bail!(
                "SO_BINDTODEVICE({iface}): {}",
                std::io::Error::last_os_error()
            );
        }
    }
    sock.set_read_timeout(Some(Duration::from_millis(500)))
        .context("configurando timeout del socket DHCP")?;
    Ok(sock)
}

unsafe fn setsockopt_int(fd: i32, level: i32, opt: i32, value: i32) -> Result<()> {
    let rc = libc::setsockopt(
        fd,
        level,
        opt,
        &value as *const i32 as *const libc::c_void,
        std::mem::size_of::<i32>() as libc::socklen_t,
    );
    if rc != 0 {
        bail!("setsockopt: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

fn acquire_lease(sock: &UdpSocket, mac: &[u8; 6], xid: u32) -> Result<Lease> {
    let dest = SocketAddrV4::new(Ipv4Addr::BROADCAST, 67);
    for _attempt in 0..3 {
        let discover = build_packet(xid, mac, DHCP_DISCOVER, None, None);
        sock.send_to(&discover, dest)
            .context("enviando DHCPDISCOVER")?;
        let Some(offer) = wait_reply(sock, xid, mac, Duration::from_secs(3), &[DHCP_OFFER])? else {
            continue;
        };
        let server_id = offer.server_id;
        let request = build_packet(xid, mac, DHCP_REQUEST, Some(offer.yiaddr), server_id);
        sock.send_to(&request, dest)
            .context("enviando DHCPREQUEST")?;
        if let Some(ack) = wait_reply(
            sock,
            xid,
            mac,
            Duration::from_secs(3),
            &[DHCP_ACK, DHCP_NAK],
        )? {
            if ack.msg_type == DHCP_NAK {
                bail!("el servidor DHCP rechazó la solicitud (NAK)");
            }
            return Ok(reply_to_lease(ack));
        }
    }
    bail!("sin respuesta DHCP (OFFER/ACK)")
}

fn renew_lease(sock: &UdpSocket, mac: &[u8; 6], xid: u32, lease: &Lease) -> Result<Lease> {
    let dest = SocketAddrV4::new(Ipv4Addr::BROADCAST, 67);
    let request = build_packet(xid, mac, DHCP_REQUEST, Some(lease.ip), lease.server_id);
    sock.send_to(&request, dest)
        .context("enviando renovación DHCPREQUEST")?;
    let Some(ack) = wait_reply(
        sock,
        xid,
        mac,
        Duration::from_secs(4),
        &[DHCP_ACK, DHCP_NAK],
    )?
    else {
        bail!("sin ACK al renovar");
    };
    if ack.msg_type == DHCP_NAK {
        bail!("NAK al renovar");
    }
    Ok(reply_to_lease(ack))
}

fn wait_reply(
    sock: &UdpSocket,
    xid: u32,
    mac: &[u8; 6],
    timeout: Duration,
    wanted_types: &[u8],
) -> Result<Option<DhcpReply>> {
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 1500];
    while Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((len, _from)) => {
                if let Ok(reply) = parse_packet(&buf[..len], xid, mac) {
                    if wanted_types.contains(&reply.msg_type) {
                        return Ok(Some(reply));
                    }
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(err) => return Err(err).context("recibiendo respuesta DHCP"),
        }
    }
    Ok(None)
}

fn reply_to_lease(reply: DhcpReply) -> Lease {
    let prefix = reply
        .subnet_mask
        .map(|mask| mask.to_bits().count_ones() as u8)
        .filter(|p| (1..=30).contains(p))
        .unwrap_or(24);
    let lease_secs = reply.lease_secs.unwrap_or(3600).clamp(30, 86400);
    Lease {
        ip: reply.yiaddr,
        prefix,
        router: reply.router.filter(|r| !r.is_unspecified()),
        dns: reply.dns,
        lease_secs,
        server_id: reply.server_id,
    }
}

fn apply_lease(iface: &str, lease: &Lease) -> Result<()> {
    run_ip(&["link", "set", iface, "up"])?;
    let _ = run_ip_allow_fail(&["addr", "flush", "dev", iface]);
    run_ip(&[
        "addr",
        "add",
        &format!("{}/{}", lease.ip, lease.prefix),
        "dev",
        iface,
    ])?;
    if let Some(router) = lease.router {
        run_ip(&["route", "replace", "default", "via", &router.to_string()])?;
    }
    Ok(())
}

fn run_ip(args: &[&str]) -> Result<()> {
    let out = Command::new("ip")
        .args(args)
        .output()
        .context("ejecutando ip dentro del router")?;
    if !out.status.success() {
        bail!(
            "ip {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

fn run_ip_allow_fail(args: &[&str]) -> bool {
    Command::new("ip")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Construye un paquete DHCP BOOTREQUEST (DISCOVER o REQUEST).
fn build_packet(
    xid: u32,
    mac: &[u8; 6],
    msg_type: u8,
    requested_ip: Option<Ipv4Addr>,
    server_id: Option<Ipv4Addr>,
) -> Vec<u8> {
    let mut packet = vec![0u8; 300];
    packet[0] = 1; // BOOTREQUEST
    packet[1] = 1; // ethernet
    packet[2] = 6; // hlen
    packet[4..8].copy_from_slice(&xid.to_be_bytes());
    packet[10..12].copy_from_slice(&0x8000u16.to_be_bytes()); // broadcast
    packet[28..34].copy_from_slice(mac);
    packet[DHCP_MAGIC_OFFSET..DHCP_OPTIONS_OFFSET].copy_from_slice(&MAGIC_COOKIE);
    let mut pos = DHCP_OPTIONS_OFFSET;
    push_option(&mut packet, &mut pos, 53, &[msg_type]);
    // Client identifier (type ethernet + MAC).
    let mut client_id = vec![1u8];
    client_id.extend_from_slice(mac);
    push_option(&mut packet, &mut pos, 61, &client_id);
    if let Some(ip) = requested_ip {
        push_option(&mut packet, &mut pos, 50, &ip.octets());
    }
    if let Some(server) = server_id {
        push_option(&mut packet, &mut pos, 54, &server.octets());
    }
    // Parameter request list: subnet, router, DNS, lease time.
    push_option(&mut packet, &mut pos, 55, &[1, 3, 6, 51]);
    packet[pos] = 255; // end
    packet
}

fn push_option(packet: &mut Vec<u8>, pos: &mut usize, code: u8, value: &[u8]) {
    if *pos + 2 + value.len() > packet.len() {
        packet.resize(*pos + 2 + value.len(), 0);
    }
    packet[*pos] = code;
    packet[*pos + 1] = value.len() as u8;
    packet[*pos + 2..*pos + 2 + value.len()].copy_from_slice(value);
    *pos += 2 + value.len();
}

/// Parsea y valida una respuesta BOOTREPLY del servidor DHCP.
fn parse_packet(data: &[u8], expected_xid: u32, expected_mac: &[u8; 6]) -> Result<DhcpReply> {
    if data.len() < DHCP_OPTIONS_OFFSET {
        bail!("respuesta DHCP demasiado corta");
    }
    if data[0] != 2 {
        bail!("no es BOOTREPLY");
    }
    if data[4..8] != expected_xid.to_be_bytes() {
        bail!("xid de DHCP no coincide");
    }
    if data[28..34] != expected_mac[..] {
        bail!("MAC de DHCP no coincide");
    }
    if data[DHCP_MAGIC_OFFSET..DHCP_OPTIONS_OFFSET] != MAGIC_COOKIE {
        bail!("cookie DHCP inválido");
    }
    let yiaddr = Ipv4Addr::new(data[16], data[17], data[18], data[19]);
    let mut reply = DhcpReply {
        msg_type: 0,
        yiaddr,
        server_id: None,
        subnet_mask: None,
        router: None,
        dns: Vec::new(),
        lease_secs: None,
    };
    let mut i = DHCP_OPTIONS_OFFSET;
    while i < data.len() {
        let code = data[i];
        i += 1;
        if code == 0 {
            continue;
        }
        if code == 255 {
            break;
        }
        if i >= data.len() {
            break;
        }
        let len = data[i] as usize;
        i += 1;
        if i + len > data.len() {
            break;
        }
        let value = &data[i..i + len];
        i += len;
        match (code, len) {
            (53, 1) => reply.msg_type = value[0],
            (1, 4) => {
                reply.subnet_mask = Some(Ipv4Addr::new(value[0], value[1], value[2], value[3]))
            }
            (3, n) if n >= 4 => {
                reply.router = Some(Ipv4Addr::new(value[0], value[1], value[2], value[3]));
            }
            (6, n) if n >= 4 => {
                let (chunks, _) = value.as_chunks::<4>();
                for chunk in chunks {
                    reply
                        .dns
                        .push(Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]));
                }
            }
            (51, 4) => {
                reply.lease_secs =
                    Some(u32::from_be_bytes([value[0], value[1], value[2], value[3]]));
            }
            (54, 4) => {
                reply.server_id = Some(Ipv4Addr::new(value[0], value[1], value[2], value[3]));
            }
            _ => {}
        }
    }
    if reply.msg_type == 0 {
        bail!("respuesta DHCP sin tipo de mensaje");
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply_packet(xid: u32, mac: &[u8; 6], msg_type: u8) -> Vec<u8> {
        let mut data = vec![0u8; 300];
        data[0] = 2;
        data[1] = 1;
        data[2] = 6;
        data[4..8].copy_from_slice(&xid.to_be_bytes());
        data[16..20].copy_from_slice(&[10, 213, 7, 50]);
        data[28..34].copy_from_slice(mac);
        data[DHCP_MAGIC_OFFSET..DHCP_OPTIONS_OFFSET].copy_from_slice(&MAGIC_COOKIE);
        let mut pos = DHCP_OPTIONS_OFFSET;
        push_option(&mut data, &mut pos, 53, &[msg_type]);
        push_option(&mut data, &mut pos, 1, &[255, 255, 255, 0]);
        push_option(&mut data, &mut pos, 3, &[10, 213, 7, 1]);
        push_option(&mut data, &mut pos, 6, &[1, 1, 1, 1, 8, 8, 8, 8]);
        push_option(&mut data, &mut pos, 51, &3600u32.to_be_bytes());
        push_option(&mut data, &mut pos, 54, &[10, 213, 7, 1]);
        data[pos] = 255;
        data
    }

    #[test]
    fn construye_y_parsea_dhcp() {
        let mac = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
        let req = build_packet(
            0x1234_5678,
            &mac,
            DHCP_REQUEST,
            Some(Ipv4Addr::new(10, 213, 7, 50)),
            Some(Ipv4Addr::new(10, 213, 7, 1)),
        );
        assert_eq!(req[0], 1);
        assert_eq!(req[28..34], mac);
        assert_eq!(req[DHCP_MAGIC_OFFSET..DHCP_OPTIONS_OFFSET], MAGIC_COOKIE);

        let ack = reply_packet(0x1234_5678, &mac, DHCP_ACK);
        let parsed = parse_packet(&ack, 0x1234_5678, &mac).expect("parsea ACK");
        assert_eq!(parsed.msg_type, DHCP_ACK);
        assert_eq!(parsed.yiaddr, Ipv4Addr::new(10, 213, 7, 50));
        assert_eq!(parsed.subnet_mask, Some(Ipv4Addr::new(255, 255, 255, 0)));
        assert_eq!(parsed.router, Some(Ipv4Addr::new(10, 213, 7, 1)));
        assert_eq!(parsed.dns.len(), 2);
        assert_eq!(parsed.lease_secs, Some(3600));
        let lease = reply_to_lease(parsed);
        assert_eq!(lease.prefix, 24);
        assert_eq!(lease.server_id, Some(Ipv4Addr::new(10, 213, 7, 1)));

        assert!(parse_packet(&ack, 0x9999_9999, &mac).is_err());
        let wrong_mac = [0x52, 0x54, 0x00, 0x00, 0x00, 0x01];
        assert!(parse_packet(&ack, 0x1234_5678, &wrong_mac).is_err());
    }
}
