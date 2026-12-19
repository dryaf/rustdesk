use crate::lan_only::{is_lan_ip, is_vpn_ip, LanInterface};
use base::config::keys::OPTION_ALLOW_VPN_CONNECTIONS;
use hbb_common::tokio::{
    net::{TcpListener, TcpSocket, TcpStream},
    task::spawn_blocking,
};
use std::{
    io::{Error, ErrorKind, Result},
    net::{IpAddr, SocketAddr, UdpSocket},
};

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn interface(entry: nix::ifaddrs::InterfaceAddress, allow_vpn: bool) -> Option<LanInterface> {
    use nix::net::if_::{if_nametoindex, InterfaceFlags as Flags};

    let name = entry.interface_name;
    let addr = entry.address?;
    let mask = entry.netmask?;
    let (ip, prefix) = if let Some(v4) = addr.as_sockaddr_in() {
        let bits = u32::from(mask.as_sockaddr_in()?.ip());
        if bits.leading_ones() != bits.count_ones() {
            return None;
        }
        (IpAddr::V4(v4.ip()), bits.leading_ones() as u8)
    } else {
        let bits = u128::from(mask.as_sockaddr_in6()?.ip());
        if bits.leading_ones() != bits.count_ones() {
            return None;
        }
        (
            IpAddr::V6(addr.as_sockaddr_in6()?.ip()),
            bits.leading_ones() as u8,
        )
    };
    if !is_lan_ip(ip)
        || prefix == 0
        || !entry.flags.contains(Flags::IFF_UP)
        || ip.is_loopback() != entry.flags.contains(Flags::IFF_LOOPBACK)
    {
        return None;
    }
    let vpn = entry.flags.contains(Flags::IFF_POINTOPOINT);
    if vpn {
        if !allow_vpn || !is_vpn_ip(ip) {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            // Linux WireGuard and layer-3 TUN devices report ARPHRD_NONE.
            let path = std::path::Path::new("/sys/class/net").join(&name);
            if std::fs::read_to_string(path.join("type")).ok()?.trim() != "65534" {
                return None;
            }
        }
        #[cfg(target_os = "macos")]
        name.strip_prefix("utun")
            .or_else(|| name.strip_prefix("tun"))?
            .parse::<u32>()
            .ok()?;
    } else if !ip.is_loopback() {
        if !entry.flags.contains(Flags::IFF_BROADCAST) {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let path = std::path::Path::new("/sys/class/net").join(&name);
            if !path.join("device").exists()
                || std::fs::read_to_string(path.join("type")).ok()?.trim() != "1"
            {
                return None;
            }
        }
        #[cfg(target_os = "macos")]
        name.strip_prefix("en")?.parse::<u32>().ok()?;
    }
    let index = if_nametoindex(name.as_str()).ok()?;
    Some(LanInterface {
        ip,
        name,
        index,
        prefix,
        vpn,
    })
}

pub(crate) fn local_interfaces() -> Vec<LanInterface> {
    interfaces(false)
}

pub(crate) fn host_interfaces() -> Vec<LanInterface> {
    interfaces(hbb_common::config::Config::get_bool_option(
        OPTION_ALLOW_VPN_CONNECTIONS,
    ))
}

fn interfaces(allow_vpn: bool) -> Vec<LanInterface> {
    #[cfg(windows)]
    return crate::platform::windows::lan::interfaces(allow_vpn);

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    match nix::ifaddrs::getifaddrs() {
        Ok(entries) => {
            return entries
                .filter_map(|entry| interface(entry, allow_vpn))
                .collect()
        }
        Err(err) => hbb_common::throttled_log!(
            std::time::Duration::from_secs(30),
            warn,
            "Cannot enumerate LAN interfaces: {err}"
        ),
    }
    #[cfg(not(windows))]
    Vec::new()
}

impl LanInterface {
    fn pin(&self, socket: &socket2::Socket) -> Result<()> {
        #[cfg(windows)]
        crate::platform::windows::lan::pin(socket, self)?;
        #[cfg(target_os = "linux")]
        socket.bind_device(Some(self.name.as_bytes()))?;
        #[cfg(target_os = "macos")]
        {
            let index = std::num::NonZeroU32::new(self.index)
                .ok_or_else(|| Error::from(ErrorKind::AddrNotAvailable))?;
            if self.ip.is_ipv4() {
                socket.bind_device_by_index_v4(Some(index))?;
            } else {
                socket.bind_device_by_index_v6(Some(index))?;
            }
        }
        Ok(())
    }

    fn tcp_socket(&self, port: u16) -> Result<TcpSocket> {
        let socket = if self.ip.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        self.pin(&socket2::SockRef::from(&socket))?;
        #[cfg(unix)]
        if port != 0 {
            socket.set_reuseaddr(true)?;
        }
        socket.bind(self.local_addr(port))?;
        Ok(socket)
    }

    pub(super) fn udp_socket(&self, port: u16) -> Result<UdpSocket> {
        use socket2::{Domain, Socket, Type};

        let socket = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
        self.pin(&socket)?;
        #[cfg(windows)]
        crate::platform::windows::lan::restrict_datagrams(&socket, self.index)?;
        let addr = if port == 0 {
            self.local_addr(0)
        } else {
            // Broadcast reception needs INADDR_ANY on the selected interface.
            socket.set_reuse_address(true)?;
            #[cfg(target_os = "macos")]
            socket.set_reuse_port(true)?;
            SocketAddr::from(([0, 0, 0, 0], port))
        };
        socket.bind(&addr.into())?;
        Ok(socket.into())
    }

    pub(crate) fn listen(&self, port: u16) -> Result<TcpListener> {
        self.tcp_socket(port)?.listen(128)
    }
}

pub(crate) async fn connect_peer(peer: SocketAddr) -> Result<TcpStream> {
    if crate::ui_interface::get_option(OPTION_ALLOW_VPN_CONNECTIONS) == "Y" {
        let peer = canonical_peer(peer);
        if is_vpn_ip(peer.ip()) {
            if let Some(tunnel) = spawn_blocking(move || vpn_route(peer)).await?? {
                return tunnel.tcp_socket(0)?.connect(peer).await;
            }
        }
    }
    connect(peer).await
}

fn vpn_route(peer: SocketAddr) -> Result<Option<LanInterface>> {
    let available = interfaces(true);
    if !available
        .iter()
        .any(|lan| lan.vpn && lan.allows_session(peer, true))
    {
        return Ok(None);
    }
    // UDP connect selects a source address without sending a datagram. Never
    // guess a tunnel from its prefix or send a TCP probe to each VPN.
    let socket = if peer.is_ipv4() {
        UdpSocket::bind("0.0.0.0:0")?
    } else {
        UdpSocket::bind("[::]:0")?
    };
    socket.connect(peer)?;
    let source = socket.local_addr()?.ip();
    let mut matches = available.into_iter().filter(|lan| lan.ip == source);
    let selected = matches.next();
    if matches.next().is_some() {
        return Err(Error::new(
            ErrorKind::AddrNotAvailable,
            "Multiple interfaces have the same source IP",
        ));
    }
    Ok(selected.filter(|lan| lan.vpn && lan.allows_session(peer, true)))
}

fn canonical_peer(peer: SocketAddr) -> SocketAddr {
    if let SocketAddr::V6(v6) = peer {
        if let Some(v4) = v6.ip().to_ipv4_mapped() {
            return SocketAddr::new(v4.into(), peer.port());
        }
    }
    peer
}

pub(crate) async fn connect(peer: SocketAddr) -> Result<TcpStream> {
    let mut peer = canonical_peer(peer);
    let lan = spawn_blocking(local_interfaces)
        .await?
        .into_iter()
        .filter(|lan| lan.allows(peer))
        .max_by_key(|lan| lan.prefix)
        .ok_or_else(|| {
            Error::new(
                ErrorKind::PermissionDenied,
                "LAN-only: no directly connected Ethernet or Wi-Fi subnet matches this address",
            )
        })?;
    if let SocketAddr::V6(v6) = &mut peer {
        if v6.ip().segments()[0] & 0xffc0 == 0xfe80 {
            v6.set_scope_id(lan.index);
        }
    }
    lan.tcp_socket(0)?.connect(peer).await
}
