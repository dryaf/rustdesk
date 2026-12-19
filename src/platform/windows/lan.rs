use crate::lan_only::{is_lan_ip, is_vpn_ip, LanInterface};
use std::{
    ffi::CStr,
    mem::{size_of, zeroed},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::windows::io::AsRawSocket,
    ptr::null_mut,
    time::Duration,
};
use winapi::{
    shared::{
        ifdef::IfOperStatusUp,
        ipifcons::{
            IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_PPP, IF_TYPE_PROP_VIRTUAL,
            IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL,
        },
        netioapi::{GetIfEntry2, MIB_IF_ROW2},
        winerror::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS},
        ws2def::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN},
        ws2ipdef::SOCKADDR_IN6,
    },
    um::{
        iphlpapi::GetAdaptersAddresses,
        iptypes::{
            GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
            IP_ADAPTER_ADDRESSES_LH,
        },
    },
};

use windows::Win32::Networking::WinSock::{
    setsockopt, WSAGetLastError, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IP_ADD_IFLIST,
    IP_IFLIST, IP_UNICAST_IF, SOCKET, SOCKET_ERROR,
};

fn set_option(
    socket: &socket2::Socket,
    level: i32,
    option: i32,
    value: [u8; 4],
) -> std::io::Result<()> {
    let handle = SOCKET(socket.as_raw_socket() as usize);
    if unsafe { setsockopt(handle, level, option, Some(&value)) } == SOCKET_ERROR {
        return Err(std::io::Error::from_raw_os_error(
            unsafe { WSAGetLastError() }.0,
        ));
    }
    Ok(())
}

pub(crate) fn pin(socket: &socket2::Socket, lan: &LanInterface) -> std::io::Result<()> {
    // Winsock takes IPv4 indices in network order and IPv6 indices in host order.
    if lan.ip.is_ipv4() {
        set_option(socket, IPPROTO_IP.0, IP_UNICAST_IF, lan.index.to_be_bytes())
    } else {
        set_option(
            socket,
            IPPROTO_IPV6.0,
            IPV6_UNICAST_IF,
            lan.index.to_ne_bytes(),
        )
    }
}

pub(crate) fn restrict_datagrams(socket: &socket2::Socket, index: u32) -> std::io::Result<()> {
    set_option(socket, IPPROTO_IP.0, IP_IFLIST, 1u32.to_ne_bytes())?;
    set_option(socket, IPPROTO_IP.0, IP_ADD_IFLIST, index.to_ne_bytes())
}

pub(crate) fn interfaces(allow_vpn: bool) -> Vec<LanInterface> {
    let mut size = 15_000;
    let mut interfaces = Vec::new();
    for _ in 0..2 {
        // Typed storage supplies the alignment required by Windows' linked structures.
        let mut buffer = vec![
            unsafe { zeroed::<IP_ADAPTER_ADDRESSES_LH>() };
            size as usize / size_of::<IP_ADAPTER_ADDRESSES_LH>() + 1
        ];
        let status = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as _,
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_MULTICAST,
                null_mut(),
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        if status == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if status == ERROR_NO_DATA {
            return interfaces;
        }
        if status != ERROR_SUCCESS {
            hbb_common::throttled_log!(
                Duration::from_secs(30),
                warn,
                "Cannot enumerate LAN interfaces: {}",
                std::io::Error::from_raw_os_error(status as _)
            );
            return interfaces;
        }
        // All returned pointers belong to buffer, which remains alive during traversal.
        unsafe {
            let mut adapter = buffer.as_ptr();
            while !adapter.is_null() {
                let loopback = (*adapter).IfType == IF_TYPE_SOFTWARE_LOOPBACK;
                let vpn = matches!(
                    (*adapter).IfType,
                    IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL | IF_TYPE_PPP
                );
                if vpn {
                    if !allow_vpn || (*adapter).OperStatus != IfOperStatusUp {
                        adapter = (*adapter).Next;
                        continue;
                    }
                } else if !loopback {
                    let mut row: MIB_IF_ROW2 = zeroed();
                    row.InterfaceLuid = (*adapter).Luid;
                    if (*adapter).OperStatus != IfOperStatusUp
                        || !matches!(
                            (*adapter).IfType,
                            IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211
                        )
                        || GetIfEntry2(&mut row) != ERROR_SUCCESS
                        || row.InterfaceAndOperStatusFlags.HardwareInterface() == 0
                    {
                        adapter = (*adapter).Next;
                        continue;
                    }
                }
                let name = if (*adapter).AdapterName.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr((*adapter).AdapterName)
                        .to_string_lossy()
                        .into_owned()
                };
                let mut address = (*adapter).FirstUnicastAddress;
                while !address.is_null() {
                    let socket = (*address).Address.lpSockaddr;
                    let length = (*address).Address.iSockaddrLength;
                    if !socket.is_null() {
                        let ip = match (*socket).sa_family as i32 {
                            AF_INET if length >= size_of::<SOCKADDR_IN>() as i32 => {
                                let addr = &*(socket as *const SOCKADDR_IN);
                                Some(IpAddr::V4(Ipv4Addr::from(
                                    addr.sin_addr.S_un.S_addr().to_ne_bytes(),
                                )))
                            }
                            AF_INET6 if length >= size_of::<SOCKADDR_IN6>() as i32 => {
                                let addr = &*(socket as *const SOCKADDR_IN6);
                                Some(IpAddr::V6(Ipv6Addr::from(*addr.sin6_addr.u.Byte())))
                            }
                            _ => None,
                        };
                        if let Some(ip) = ip {
                            let prefix = (*address).OnLinkPrefixLength;
                            let index = if ip.is_ipv4() {
                                (*adapter).u.s().IfIndex
                            } else {
                                (*adapter).Ipv6IfIndex
                            };
                            if ip.is_loopback() == loopback
                                && is_lan_ip(ip)
                                && (!vpn || is_vpn_ip(ip))
                                && index != 0
                                && prefix > 0
                                && prefix <= if ip.is_ipv4() { 32 } else { 128 }
                            {
                                interfaces.push(LanInterface {
                                    ip,
                                    name: name.clone(),
                                    index,
                                    prefix,
                                    vpn,
                                });
                            }
                        }
                    }
                    address = (*address).Next;
                }
                adapter = (*adapter).Next;
            }
        }
        return interfaces;
    }
    hbb_common::throttled_log!(
        Duration::from_secs(30),
        warn,
        "LAN interface list changed during enumeration"
    );
    interfaces
}

#[cfg(test)]
#[test]
fn lan_interface_enumeration_includes_loopback() {
    assert!(interfaces(false)
        .iter()
        .any(|lan| lan.ip.is_loopback() && !lan.name.is_empty()));
}
