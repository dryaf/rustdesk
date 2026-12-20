use crate::lan_only::LanInterface;
use base::config::keys::OPTION_LAN_MODE;
#[cfg(not(target_os = "ios"))]
use hbb_common::whoami;
use hbb_common::{
    allow_err,
    anyhow::bail,
    config::{self, Config, RENDEZVOUS_PORT},
    log,
    protobuf::Message as _,
    rendezvous_proto::*,
    tokio::{
        self,
        sync::mpsc::{channel, Receiver},
        time::Instant,
    },
    ResultType,
};

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::Arc,
};

mod discovery;
mod network;
pub(crate) mod secure;

pub(crate) use network::{
    connect, connect_peer, display_interfaces, host_interfaces, local_interfaces,
};

pub(crate) fn hosting_enabled() -> bool {
    !config::is_outgoing_only()
        && crate::lan_only::hosts(&Config::get_option(OPTION_LAN_MODE))
        && !Config::get_bool_option("stop-service")
}

pub(crate) fn can_control() -> bool {
    !config::is_incoming_only() && crate::ui_interface::get_option(OPTION_LAN_MODE) != "host"
}

pub(crate) fn addresses() -> String {
    let port = crate::ui_interface::get_option("direct-access-port")
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .unwrap_or((RENDEZVOUS_PORT + 2) as u16);
    display_interfaces()
        .into_iter()
        .map(|lan| format!("{}   {}", lan.name, SocketAddr::new(lan.ip, port)))
        .collect::<Vec<_>>()
        .join("\n")
}

type Message = RendezvousMessage;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn lan_interface_enumeration_includes_loopback() {
    assert!(local_interfaces()
        .iter()
        .any(|lan| lan.ip.is_loopback() && !lan.name.is_empty()));
}

fn discovery_enabled() -> bool {
    let key = base::config::keys::OPTION_ENABLE_LAN_DISCOVERY;
    can_control() && config::option2bool(key, &crate::ui_interface::get_option(key))
}

#[cfg(not(target_os = "ios"))]
fn can_respond() -> bool {
    hosting_enabled() && Config::get_bool_option(base::config::keys::OPTION_ENABLE_LAN_DISCOVERY)
}

#[cfg(not(target_os = "ios"))]
pub(super) fn start_listening() -> ResultType<()> {
    use std::{io::ErrorKind, time::Duration};

    let mut listeners: Vec<(LanInterface, UdpSocket)> = Vec::new();
    let mut buf = [0; 2048];
    loop {
        if !can_respond() {
            listeners.clear();
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let interfaces = local_interfaces();
        listeners.retain(|(lan, _)| interfaces.contains(lan));
        for lan in interfaces {
            if !lan.ip.is_ipv4()
                || lan.ip.is_loopback()
                || listeners.iter().any(|(bound, _)| *bound == lan)
            {
                continue;
            }
            match lan.udp_socket(get_broadcast_port()) {
                Ok(socket) => {
                    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
                    listeners.push((lan, socket));
                }
                Err(err) => hbb_common::throttled_log!(
                    Duration::from_secs(30),
                    warn,
                    "Cannot listen for discovery on {}: {err}",
                    lan.ip
                ),
            }
        }
        if listeners.is_empty() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && can_respond() {
            for (lan, socket) in &listeners {
                match socket.recv_from(&mut buf) {
                    Ok((len, addr)) if lan.allows(addr) && can_respond() => {
                        if let Err(err) = reply_to_ping(lan, addr, &buf[..len]) {
                            hbb_common::throttled_log!(
                                Duration::from_secs(30),
                                warn,
                                "Cannot reply to LAN discovery: {err}"
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(err)
                        if matches!(
                            err.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) => {}
                    Err(err) => return Err(err.into()),
                }
            }
        }
    }
}

#[cfg(not(target_os = "ios"))]
fn reply_to_ping(lan: &LanInterface, addr: SocketAddr, buf: &[u8]) -> ResultType<()> {
    let Some(rendezvous_message::Union::PeerDiscovery(p)) = Message::parse_from_bytes(buf)?.union
    else {
        return Ok(());
    };
    let id = Config::get_id();
    if p.cmd != "ping" || p.id == id {
        return Ok(());
    }
    let mut hostname = crate::whoami_hostname();
    if hostname == "localhost" {
        hostname = "unknown".to_owned();
    }
    let mut reply = Message::new();
    reply.set_peer_discovery(PeerDiscovery {
        cmd: "pong".to_owned(),
        mac: get_mac(lan),
        id,
        hostname,
        username: crate::platform::get_active_username(),
        platform: whoami::platform().to_string(),
        ..Default::default()
    });
    if can_respond() {
        lan.udp_socket(0)?.send_to(&reply.write_to_bytes()?, addr)?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
pub async fn discover() -> ResultType<()> {
    if !discovery_enabled() {
        return Ok(());
    }
    let sockets = tokio::task::spawn_blocking(create_broadcast_sockets).await?;
    let peers = config::LanPeers::load().peers;
    send_query(&sockets)?;
    let deadline = Instant::now() + discovery::SCAN_DURATION;
    let rx = spawn_wait_responses(sockets, deadline);
    handle_received_peers(rx, deadline, peers).await?;

    log::info!("discover ping done");
    Ok(())
}

pub fn send_wol(id: String) {
    if !can_control() {
        return;
    }
    let peers = config::LanPeers::load();
    let Some(peer) = peers.peers.iter().find(|peer| peer.id == id) else {
        return;
    };
    let interfaces = local_interfaces();
    for (ip, mac) in &peer.ip_mac {
        let (Ok(ip), Ok(mac)) = (ip.parse::<IpAddr>(), mac.parse::<wol::MacAddr>()) else {
            continue;
        };
        // wol::send_wol cannot pin a socket to a device when routes overlap.
        let mut packet = [0xff; 102];
        for chunk in packet[6..].chunks_exact_mut(6) {
            chunk.copy_from_slice(&mac.0);
        }
        for lan in &interfaces {
            if lan.ip.is_ipv4() && !lan.ip.is_loopback() && lan.allows(SocketAddr::new(ip, 9)) {
                allow_err!(lan.udp_socket(0).and_then(|socket| {
                    socket.set_broadcast(true)?;
                    socket.send_to(&packet, SocketAddr::from(([255, 255, 255, 255], 9)))
                }));
            }
        }
    }
}

#[inline]
fn get_broadcast_port() -> u16 {
    (RENDEZVOUS_PORT + 3) as _
}

fn get_mac(_lan: &LanInterface) -> String {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    match mac_address::mac_address_by_name(&_lan.name) {
        Ok(Some(mac)) => return mac.to_string(),
        Ok(None) => {}
        Err(err) => log::trace!("Cannot read LAN MAC address: {err}"),
    }
    String::new()
}

#[derive(Default)]
struct BroadcastSockets {
    sockets: Vec<(UdpSocket, LanInterface)>,
    local_macs: HashMap<IpAddr, String>,
}

fn create_broadcast_sockets() -> BroadcastSockets {
    let mut broadcast = BroadcastSockets::default();
    for lan in local_interfaces() {
        if lan.ip.is_ipv4() && !lan.ip.is_loopback() {
            match lan.udp_socket(0).and_then(|s| {
                s.set_broadcast(true)?;
                Ok(s)
            }) {
                Ok(socket) => {
                    let mac = get_mac(&lan);
                    if !mac.is_empty() {
                        broadcast.local_macs.insert(lan.ip, mac);
                    }
                    broadcast.sockets.push((socket, lan));
                }
                Err(err) => log::trace!("Cannot bind LAN discovery socket: {err}"),
            }
        }
    }
    broadcast
}

fn send_query(broadcast: &BroadcastSockets) -> ResultType<()> {
    if broadcast.sockets.is_empty() {
        bail!("Found no bindable ipv4 addresses");
    }

    let mut msg_out = Message::new();
    // We may not be able to get the mac address on mobile platforms.
    // So we need to use the id to avoid discovering ourselves.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let id = crate::ui_interface::get_id();
    // `crate::ui_interface::get_id()` will cause error:
    // `get_id()` uses async code with `current_thread`, which is not allowed in this context.
    //
    // No need to get id for desktop platforms.
    // We can use the mac address to identify the device.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let id = "".to_owned();
    let peer = PeerDiscovery {
        cmd: "ping".to_owned(),
        id,
        ..Default::default()
    };
    msg_out.set_peer_discovery(peer);
    let out = msg_out.write_to_bytes()?;
    let maddr = SocketAddr::from(([255, 255, 255, 255], get_broadcast_port()));
    for (socket, _) in &broadcast.sockets {
        if !discovery_enabled() {
            break;
        }
        allow_err!(socket.send_to(&out, maddr));
    }
    log::info!("discover ping sent");
    Ok(())
}

fn wait_response(
    socket: UdpSocket,
    lan: LanInterface,
    timeout: Option<std::time::Duration>,
    scan: Arc<discovery::Scan>,
) -> ResultType<()> {
    socket.set_read_timeout(timeout)?;
    while scan.is_open() && discovery_enabled() {
        let mut buf = [0; 2048];
        if let Some((len, addr)) = scan.accept(socket.recv_from(&mut buf))? {
            if !lan.allows(addr) || !discovery_enabled() {
                continue;
            }
            if let Ok(msg_in) = Message::parse_from_bytes(&buf[0..len]) {
                match msg_in.union {
                    Some(rendezvous_message::Union::PeerDiscovery(p)) => {
                        if p.cmd == "pong" {
                            if !discovery::valid_peer(&p) {
                                continue;
                            }

                            let local_mac = scan.local_macs.get(&lan.ip);
                            if p.mac.is_empty() || local_mac != Some(&p.mac) {
                                scan.submit(config::DiscoveryPeer {
                                    id: addr.ip().to_string(),
                                    ip_mac: HashMap::from([(addr.ip().to_string(), p.mac.clone())]),
                                    username: p.username.clone(),
                                    hostname: p.hostname.clone(),
                                    platform: p.platform.clone(),
                                    online: true,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn spawn_wait_responses(
    broadcast: BroadcastSockets,
    deadline: Instant,
) -> Receiver<config::DiscoveryPeer> {
    let (tx, rx) = channel(discovery::MAX_PEERS);
    let tx = Arc::new(discovery::Scan::new(deadline, tx, broadcast.local_macs));
    for (socket, lan) in broadcast.sockets {
        let tx_clone = tx.clone();
        std::thread::spawn(move || {
            allow_err!(wait_response(
                socket,
                lan,
                Some(std::time::Duration::from_millis(10)),
                tx_clone
            ));
        });
    }
    rx
}

async fn handle_received_peers(
    mut rx: Receiver<config::DiscoveryPeer>,
    deadline: Instant,
    cached: Vec<config::DiscoveryPeer>,
) -> ResultType<()> {
    let mut peers = cached;
    peers.iter_mut().for_each(|peer| {
        peer.online = false;
    });

    let incremental = discovery::incremental_saves(&peers);
    let mut last_write_time: Option<Instant> = None;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            data = rx.recv() => match data {
                Some(peer) if Instant::now() < deadline => {
                    let previous = peers.iter().position(|p| p.is_same_peer(&peer))
                        .or_else(|| peers.iter().position(|p| p.id == peer.id))
                        .map(|i| peers.remove(i));
                    let Some(peer) = discovery::merge(peer, previous, peers.len()) else {
                        continue;
                    };
                    peers.insert(0, peer);
                    if incremental && last_write_time.map(|t| t.elapsed().as_millis() > 300).unwrap_or(true) {
                        config::LanPeers::store(&peers);
                        #[cfg(feature = "flutter")]
                        crate::flutter_ffi::main_load_lan_peers();
                        last_write_time = Some(Instant::now());
                    }
                }
                _ => {
                    break
                }
            }
        }
    }

    config::LanPeers::store(&peers);
    #[cfg(feature = "flutter")]
    crate::flutter_ffi::main_load_lan_peers();
    Ok(())
}
