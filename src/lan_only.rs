use std::{
    io::{Error, ErrorKind, Result},
    net::{IpAddr, SocketAddr},
};

pub(crate) fn hosts(mode: &str) -> bool {
    matches!(mode, "host" | "both")
}

pub(crate) fn select_interface(
    interfaces: &[LanInterface],
    peer: SocketAddr,
) -> Result<&LanInterface> {
    let mut candidates = interfaces.iter().filter(|lan| lan.allows(peer));
    let best = candidates
        .clone()
        .max_by_key(|lan| lan.prefix)
        .ok_or_else(|| {
            Error::new(
                ErrorKind::PermissionDenied,
                "LAN-only: no directly connected Ethernet or Wi-Fi subnet matches this address",
            )
        })?;
    if candidates.any(|lan| lan.prefix == best.prefix && lan.index != best.index) {
        return Err(Error::new(
            ErrorKind::AddrNotAvailable,
            "Multiple LAN interfaces match this address. Use a unique subnet or an IPv6 scope ID.",
        ));
    }
    Ok(best)
}

pub fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => {
            if let Some(ip) = ip.to_ipv4_mapped() {
                return is_lan_ip(IpAddr::V4(ip));
            }
            ip.is_loopback()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

pub(crate) fn is_vpn_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => (ip.segments()[0] & 0xfe00) == 0xfc00,
    }
}

pub fn peer_addr(peer: &str, default_port: u16) -> Result<SocketAddr> {
    // Parse literals before opening a socket: DNS and proxies can leave the LAN.
    let addr = peer.parse::<SocketAddr>().ok().or_else(|| {
        peer.parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, default_port))
    });
    match addr {
        Some(addr) if addr.port() != 0 && is_lan_ip(addr.ip()) => Ok(addr),
        _ => Err(Error::new(
            ErrorKind::PermissionDenied,
            "LAN-only: enter a private or link-local IP address, optionally with a port",
        )),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LanInterface {
    pub ip: IpAddr,
    pub name: String,
    pub index: u32,
    pub prefix: u8,
    pub vpn: bool,
}

impl LanInterface {
    pub fn allows_session(&self, peer: SocketAddr, allow_vpn: bool) -> bool {
        if !self.vpn {
            return self.allows(peer);
        }
        // WireGuard often assigns a single /32 or /128. Its routes define reachable peers.
        allow_vpn
            && is_vpn_ip(self.ip)
            && is_vpn_ip(peer.ip())
            && match (self.ip, peer) {
                (IpAddr::V4(_), SocketAddr::V4(_)) => true,
                (IpAddr::V6(_), SocketAddr::V6(v6)) => {
                    v6.scope_id() == 0 || v6.scope_id() == self.index
                }
                _ => false,
            }
    }

    pub fn allows(&self, peer: SocketAddr) -> bool {
        if self.vpn
            || self.prefix == 0
            || !is_lan_ip(peer.ip())
            || !is_lan_ip(self.ip)
            || peer.ip().is_loopback() != self.ip.is_loopback()
        {
            return false;
        }
        match (self.ip, peer) {
            (IpAddr::V4(local), SocketAddr::V4(remote)) if self.prefix <= 32 => {
                let difference = u32::from(local) ^ u32::from(*remote.ip());
                difference.leading_zeros() >= self.prefix.into()
            }
            (IpAddr::V6(local), SocketAddr::V6(remote)) if self.prefix <= 128 => {
                let difference = u128::from(local) ^ u128::from(*remote.ip());
                difference.leading_zeros() >= self.prefix.into()
                    && (remote.scope_id() == 0 || remote.scope_id() == self.index)
            }
            _ => false,
        }
    }

    pub fn local_addr(&self, port: u16) -> SocketAddr {
        let mut addr = SocketAddr::new(self.ip, port);
        if let SocketAddr::V6(v6) = &mut addr {
            if v6.ip().segments()[0] & 0xffc0 == 0xfe80 {
                v6.set_scope_id(self.index);
            }
        }
        addr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_hosting_requires_an_explicit_role() {
        assert!(!hosts("") && !hosts("client") && !hosts("unknown"));
        assert!(hosts("host") && hosts("both"));
    }

    #[test]
    fn lan_ambiguous_routes_require_a_scope() {
        let links = [3, 4].map(|index| LanInterface {
            ip: "fe80::2".parse().unwrap(),
            name: format!("en{index}"),
            prefix: 64,
            vpn: false,
            index,
        });
        let peer = |value| peer_addr(value, 21118).unwrap();
        assert!(select_interface(&links, peer("fe80::1")).is_err());
        assert_eq!(
            select_interface(&links, peer("[fe80::1%3]:21118"))
                .unwrap()
                .index,
            3
        );
    }

    #[test]
    fn lan_requires_a_matching_subnet_and_scope() {
        let mut lan = LanInterface {
            ip: "192.168.1.130".parse().unwrap(),
            name: "en0".into(),
            prefix: 25,
            vpn: false,
            index: 3,
        };
        let peer = |value| peer_addr(value, 21118).unwrap();
        assert!(lan.allows(peer("192.168.1.254")));
        assert!(!lan.allows(peer("192.168.1.1")));
        assert!(!lan.allows(peer("10.0.0.1")));
        assert!(!lan.allows_session(peer("10.0.0.1"), true));
        lan.prefix = 0;
        assert!(!lan.allows(peer("192.168.1.254")));
        lan.ip = "fe80::2".parse().unwrap();
        lan.prefix = 64;
        assert!(lan.allows(peer("[fe80::1%3]:21118")));
        assert!(!lan.allows(peer("[fe80::1%4]:21118")));
        assert!(!lan.allows(peer("fd00::1")));
        assert_eq!(lan.local_addr(21118), peer("[fe80::2%3]:21118"));
    }

    #[test]
    fn lan_vpn_sessions_require_opt_in_and_private_addresses() {
        let mut tunnel = LanInterface {
            ip: "10.8.0.1".parse().unwrap(),
            name: "wg0".into(),
            prefix: 32,
            index: 4,
            vpn: true,
        };
        let peer = "10.8.0.2:21118".parse().unwrap();
        assert!(!tunnel.allows_session(peer, false));
        assert!(tunnel.allows_session(peer, true));
        assert!(!tunnel.allows(peer));
        for ip in [
            "8.8.8.8:21118",
            "127.0.0.1:21118",
            "169.254.0.1:21118",
            "[fd00::2]:21118",
        ] {
            assert!(!tunnel.allows_session(ip.parse().unwrap(), true));
        }
        tunnel.ip = "fd00::1".parse().unwrap();
        tunnel.prefix = 128;
        assert!(tunnel.allows_session("[fd00::2]:21118".parse().unwrap(), true));
        assert!(!tunnel.allows_session("[2001:db8::1]:21118".parse().unwrap(), true));
    }

    #[test]
    fn accepts_lan_literals_and_ports() {
        for peer in [
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.20",
            "169.254.1.2",
            "127.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "[fe80::1%3]:21118",
            "[::ffff:192.168.1.2]:21118",
        ] {
            assert!(peer_addr(peer, 21118).is_ok(), "{peer}");
        }
        assert_eq!(peer_addr("192.168.1.20", 21118).unwrap().port(), 21118);
        assert_eq!(
            peer_addr("192.168.1.20:12345", 21118).unwrap().port(),
            12345
        );
    }

    #[test]
    fn rejects_public_addresses_names_and_server_ids() {
        for peer in [
            "8.8.8.8",
            "1.1.1.1:21118",
            "172.32.0.1",
            "2001:4860:4860::8888",
            "[::ffff:8.8.8.8]:21118",
            "0.0.0.0",
            "::",
            "255.255.255.255",
            "224.0.0.1",
            "ff02::1",
            "localhost",
            "pc.local:21118",
            "123456789",
            "rustdesk.com:21118",
            "192.168.1.1:0",
            "192.168.1.1/r",
            "192.168.1.1@rustdesk.com",
            "https://192.168.1.1",
        ] {
            assert!(peer_addr(peer, 21118).is_err(), "{peer}");
        }
    }
}
