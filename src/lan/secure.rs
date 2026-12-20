use base::message_proto::{message, LoginResponse, Message, PublicKey, SignedId};
use hbb_common::{
    anyhow::{anyhow, bail},
    config::{Config, CONNECT_TIMEOUT},
    protobuf::Message as _,
    rendezvous_proto::IdPk,
    sodiumoxide::crypto::{box_, sign},
    tcp::{Encrypt, KxTranscript},
    timeout, tokio, ResultType, Stream,
};
use std::{
    fs,
    io::{ErrorKind, Write},
    net::SocketAddr,
    path::Path,
};

const PROTOCOL: &str = "rustdesk-lan-v1";
const UPGRADE: &str = "Encrypted LAN connection required. Update RustDesk LAN on both devices.";
const VERSION: u32 = 1;

async fn receive(stream: &mut Stream) -> ResultType<message::Union> {
    let frame = stream.next().await.ok_or_else(|| anyhow!(UPGRADE))??;
    Message::parse_from_bytes(&frame)?
        .union
        .ok_or_else(|| anyhow!(UPGRADE))
}

pub(crate) async fn accept(stream: &mut Stream) -> ResultType<()> {
    // Older controllers wait silently for a plaintext password challenge.
    match timeout(5000, receive(stream)).await {
        Ok(Ok(message::Union::SignedId(hello))) if hello.id.as_ref() == PROTOCOL.as_bytes() => {}
        Ok(Err(err)) => return Err(err),
        _ => {
            let mut response = LoginResponse::new();
            response.set_error(UPGRADE.into());
            let mut msg = Message::new();
            msg.set_login_response(response);
            timeout(1000, stream.send(&msg)).await??;
            bail!(UPGRADE);
        }
    }
    let pair = tokio::task::spawn_blocking(Config::get_key_pair).await?;
    timeout(CONNECT_TIMEOUT, respond(stream, pair)).await?
}

async fn respond(stream: &mut Stream, (secret, public): (Vec<u8>, Vec<u8>)) -> ResultType<()> {
    let identity =
        sign::SecretKey::from_slice(&secret).ok_or_else(|| anyhow!("Invalid host key"))?;
    if public.len() != sign::PUBLICKEYBYTES {
        bail!("Invalid host public key");
    }
    let (pk, sk) = box_::gen_keypair();
    let offer = IdPk {
        id: PROTOCOL.into(),
        pk: pk.0.to_vec().into(),
        kx_version: VERSION,
        ..Default::default()
    };
    // A LAN peer has no ID server. Prefix the signed offer with the signing
    // public key, which the controller verifies against its local pin.
    let mut signed = public;
    signed.extend(sign::sign(&offer.write_to_bytes()?, &identity));
    let mut msg = Message::new();
    msg.set_signed_id(SignedId {
        id: signed.into(),
        ..Default::default()
    });
    stream.send(&msg).await?;
    let message::Union::PublicKey(reply) = receive(stream).await? else {
        bail!(UPGRADE);
    };
    if reply.kx_version != VERSION {
        bail!(UPGRADE);
    }
    let key = Encrypt::decode(&reply.symmetric_value, &reply.asymmetric_value, &sk)?;
    stream.set_negotiated_key(
        key,
        false,
        &KxTranscript {
            initiator_pk: &reply.asymmetric_value,
            responder_pk: &pk.0,
            advertised: VERSION,
            picked: VERSION,
        },
    )
}

pub(crate) async fn connect(stream: &mut Stream) -> ResultType<Vec<u8>> {
    stream.set_max_packet_length(4096);
    let mut msg = Message::new();
    msg.set_signed_id(SignedId {
        id: PROTOCOL.as_bytes().into(),
        ..Default::default()
    });
    stream.send(&msg).await?;
    let message::Union::SignedId(offer) = receive(stream).await? else {
        bail!(UPGRADE);
    };
    if offer.id.len() <= sign::PUBLICKEYBYTES {
        bail!("Missing LAN host identity");
    }
    let (public, signed) = offer.id.split_at(sign::PUBLICKEYBYTES);
    let identity =
        sign::PublicKey::from_slice(public).ok_or_else(|| anyhow!("Invalid host key"))?;
    let (protocol, pk, _, version) = crate::common::decode_id_pk_dtls(signed, &identity)?;
    if protocol != PROTOCOL || version != VERSION {
        bail!(UPGRADE);
    }
    let (initiator, sealed, key) = crate::common::create_symmetric_key_msg(pk);
    msg.set_public_key(PublicKey {
        asymmetric_value: initiator.clone(),
        symmetric_value: sealed,
        kx_version: VERSION,
        ..Default::default()
    });
    stream.send(&msg).await?;
    stream.set_negotiated_key(
        key,
        true,
        &KxTranscript {
            initiator_pk: &initiator,
            responder_pk: &pk,
            advertised: VERSION,
            picked: VERSION,
        },
    )?;
    stream.set_max_packet_length(usize::MAX);
    Ok(public.to_vec())
}

pub(crate) fn check_pin(
    dir: &Path,
    addr: SocketAddr,
    fingerprint: &str,
    save: bool,
) -> ResultType<bool> {
    if !dir.is_absolute() {
        bail!("LAN host configuration directory unavailable");
    }
    let path = dir.join(addr.to_string().replace(':', "_"));
    if save {
        fs::create_dir_all(dir)?;
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => file.write_all(fingerprint.as_bytes())?,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err.into()),
        }
    }
    match fs::read_to_string(&path) {
        Ok(saved) if saved == fingerprint => Ok(true),
        Ok(_) => bail!(
            "Host fingerprint changed for {addr}. Verify {fingerprint} on the host before removing {}",
            path.display()
        ),
        Err(err) if !save && err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

// The stream reserves zero- and one-byte frames for unencrypted heartbeats.
// Prefix forwarded bytes so a heartbeat can never become application data.
pub(crate) async fn send_forward(stream: &mut Stream, data: &[u8]) -> ResultType<()> {
    stream.send_raw([b"PF".as_slice(), data].concat()).await
}

pub(crate) fn forward_data(mut frame: bytes::BytesMut) -> ResultType<bytes::BytesMut> {
    if !frame.starts_with(b"PF") {
        bail!("Invalid encrypted forwarding frame");
    }
    Ok(frame.split_off(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Stream, Stream) {
        let (a, b) = tokio::io::duplex(8192);
        let make = |io| {
            Stream::Tcp(hbb_common::tcp::FramedStream::from(
                io,
                "127.0.0.1:21118".parse().unwrap(),
            ))
        };
        (make(a), make(b))
    }

    #[tokio::test]
    async fn lan_encrypted_session_and_forwarding() {
        let (mut client, mut host) = pair();
        let (pk, sk) = sign::gen_keypair();
        let (identity, accepted) = tokio::join!(connect(&mut client), async {
            assert!(matches!(
                receive(&mut host).await.unwrap(),
                message::Union::SignedId(_)
            ));
            respond(&mut host, (sk.0.to_vec(), pk.0.to_vec())).await
        });
        accepted.unwrap();
        assert_eq!(identity.unwrap(), pk.0);
        assert!(client.is_secured() && host.is_secured());
        let mut msg = Message::new();
        msg.set_hash(Default::default());
        host.send(&msg).await.unwrap();
        assert!(matches!(
            receive(&mut client).await.unwrap(),
            message::Union::Hash(_)
        ));
        msg.set_login_request(Default::default());
        client.send(&msg).await.unwrap();
        assert!(matches!(
            receive(&mut host).await.unwrap(),
            message::Union::LoginRequest(_)
        ));
        send_forward(&mut client, b"x").await.unwrap();
        assert_eq!(
            &forward_data(host.next().await.unwrap().unwrap()).unwrap()[..],
            b"x"
        );
        send_forward(&mut host, b"reply").await.unwrap();
        assert_eq!(
            &forward_data(client.next().await.unwrap().unwrap()).unwrap()[..],
            b"reply"
        );
        assert!(forward_data(bytes::BytesMut::from(&b"x"[..])).is_err());
    }

    #[tokio::test]
    async fn lan_host_rejects_plaintext_login() {
        let (mut client, mut host) = pair();
        let mut msg = Message::new();
        msg.set_login_request(Default::default());
        client.send(&msg).await.unwrap();
        assert!(accept(&mut host).await.is_err());
        let message::Union::LoginResponse(response) = receive(&mut client).await.unwrap() else {
            panic!("expected an upgrade error");
        };
        assert_eq!(response.error(), UPGRADE);
    }

    #[test]
    fn lan_host_pin_refuses_replacement() {
        let dir =
            std::env::temp_dir().join(format!("lan-hosts-{}", hbb_common::rand::random::<u128>()));
        let addr = "192.168.1.2:21118".parse().unwrap();
        assert!(!check_pin(&dir, addr, "first", false).unwrap());
        assert!(check_pin(&dir, addr, "first", true).unwrap());
        assert!(check_pin(&dir, addr, "changed", true).is_err());
        assert!(check_pin(&dir, addr, "first", false).unwrap());
        fs::remove_file(dir.join("192.168.1.2_21118")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[tokio::test]
    async fn lan_refuses_plaintext_challenge() {
        let (mut client, mut host) = pair();
        let mut msg = Message::new();
        msg.set_hash(Default::default());
        host.send(&msg).await.unwrap();
        assert_eq!(connect(&mut client).await.unwrap_err().to_string(), UPGRADE);
    }
}
