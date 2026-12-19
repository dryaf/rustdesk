use crate::{
    lan_only::LanInterface,
    server::{check_zombie, new as new_server, ConnectionMeta, ServerPtr},
};
use base::config::keys::OPTION_ALLOW_VPN_CONNECTIONS;
use hbb_common::{
    allow_err,
    config::{self, option2bool, Config, RENDEZVOUS_PORT},
    futures::future::select_all,
    log, tokio,
};

// Kept for the existing IPC and UI bindings; this host only listens on the LAN.
pub struct RendezvousMediator;

static LISTENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn lan_listening() -> bool {
    LISTENING.load(std::sync::atomic::Ordering::Relaxed)
}

impl RendezvousMediator {
    pub fn restart() {}

    pub async fn start_all() {
        if config::is_outgoing_only() {
            std::future::pending::<()>().await;
            return;
        }
        check_zombie();
        let server = new_server();
        std::thread::spawn(|| {
            allow_err!(crate::lan::start_listening());
        });
        scrap::codec::test_av1();
        direct_server(server).await;
    }
}

pub(crate) static NEEDS_DEPLOY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "android")]
pub(crate) fn reset_needs_deploy_notification() {}

pub struct CheckIfResendPk;
impl CheckIfResendPk {
    pub fn new() -> Self {
        Self
    }
}

fn get_direct_port() -> u16 {
    Config::get_option("direct-access-port")
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .unwrap_or((RENDEZVOUS_PORT + 2) as u16)
}

async fn direct_server(server: ServerPtr) {
    let mut listeners: Vec<(LanInterface, tokio::net::TcpListener)> = Vec::new();
    let mut port = 0;
    let mut refresh = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        tokio::select! {
            biased;
            _ = refresh.tick() => {
                if option2bool("stop-service", &Config::get_option("stop-service")) {
                    listeners.clear();
                    LISTENING.store(false, std::sync::atomic::Ordering::Relaxed);
                    server.write().unwrap().close_connections();
                    continue;
                }
                let requested = get_direct_port();
                if port != requested {
                    listeners.clear();
                    port = requested;
                }
                let interfaces = match tokio::task::spawn_blocking(crate::lan::host_interfaces).await {
                    Ok(interfaces) => interfaces,
                    Err(err) => {
                        hbb_common::throttled_log!(std::time::Duration::from_secs(30), warn,
                            "LAN interface lookup failed: {err}");
                        Vec::new()
                    }
                };
                listeners.retain(|(lan, _)| interfaces.contains(lan));
                for lan in interfaces {
                    if listeners.iter().any(|(bound, _)| bound == &lan) {
                        continue;
                    }
                    match lan.listen(port) {
                        Ok(listener) => listeners.push((lan, listener)),
                        Err(err) => hbb_common::throttled_log!(
                            std::time::Duration::from_secs(30), warn,
                            "Cannot listen on {}: {err}", lan.local_addr(port)
                        ),
                    }
                }
                LISTENING.store(
                    listeners.iter().any(|(lan, _)| !lan.ip.is_loopback()),
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            result = async {
                let pending = listeners.iter().map(|(_, l)| Box::pin(l.accept()));
                let (result, index, _) = select_all(pending).await;
                (result, index)
            }, if !listeners.is_empty() => {
                let (Ok((stream, addr)), index) = result else {
                    hbb_common::throttled_log!(std::time::Duration::from_secs(30), warn,
                        "LAN accept failed: {:?}", result.0);
                    listeners.swap_remove(result.1);
                    continue;
                };
                let lan = &listeners[index].0;
                let allow_vpn = lan.vpn && Config::get_bool_option(OPTION_ALLOW_VPN_CONNECTIONS);
                if !lan.allows_session(addr, allow_vpn) {
                    continue;
                }
                allow_err!(stream.set_nodelay(true));
                let local_addr = lan.local_addr(port);
                let server = server.clone();
                tokio::spawn(async move {
                    allow_err!(
                        crate::server::create_tcp_connection(
                            server,
                            hbb_common::Stream::from(stream, local_addr),
                            addr,
                            false,
                            ConnectionMeta::default(), // Direct connections don't have server-side user context.
                        )
                        .await
                    );
                });
            }
        }
    }
}
