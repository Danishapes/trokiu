#![allow(unused_assignments)]
//! Prueba de voz de punta a punta contra un servidor encendido:
//!   voice_smoke ws://127.0.0.1:8721/ws
//! Ana entra a la voz sin UDP (todo por WebSocket); Beto intenta UDP.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::UdpSocket;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{
    ChannelKind, ClientMsg, ServerMsg,
    voice::{self, Crypt, FLAG_SPEAKING, KIND_AUDIO, KIND_PING},
};

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
}

async fn send_bin(ws: &mut Ws, b: Vec<u8>) {
    ws.send(Message::Binary(b.into())).await.unwrap();
}

/// Espera un mensaje de texto que cumpla la condición (salta los demás).
async fn recv_until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let msg = tokio::time::timeout(left, ws.next())
            .await
            .unwrap_or_else(|_| panic!("no llegó: {what}"))
            .expect("conexión cerrada")
            .unwrap();
        if let Message::Text(t) = msg {
            let m: ServerMsg = serde_json::from_str(t.as_str()).unwrap();
            if f(&m) {
                return m;
            }
        }
    }
}

/// Siguiente paquete binario por el WebSocket (o None si no llega a tiempo).
async fn ws_packet(ws: &mut Ws, wait: Duration) -> Option<Vec<u8>> {
    let end = Instant::now() + wait;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => return Some(b.to_vec()),
            Ok(Some(Ok(_))) => continue,
            _ => return None,
        }
    }
}

async fn udp_packet(sock: &UdpSocket, wait: Duration) -> Option<Vec<u8>> {
    let mut buf = [0u8; 1500];
    match tokio::time::timeout(wait, sock.recv(&mut buf)).await {
        Ok(Ok(n)) => Some(buf[..n].to_vec()),
        _ => None,
    }
}

async fn account(url: &str, name: &str) -> (Ws, trokiu_proto::User) {
    let (mut ws, _) = connect_async_with_config(url, None, true).await.expect("no conecta");
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match recv_until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. } | ServerMsg::Error { .. })).await {
        ServerMsg::Ready { user, .. } => (ws, user),
        other => panic!("registro falló: {other:?}"),
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let hostport = rest.split('/').next().unwrap_or(rest);
    hostport.rsplit_once(':').map(|(h, _)| h).unwrap_or(hostport).to_string()
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let url = std::env::args().nth(1).unwrap_or_else(|| "ws://127.0.0.1:8721/ws".into());
    let tag = std::process::id() % 100000;

    let (mut ana, ana_u) = account(&url, &format!("vana{tag}")).await;
    let (mut beto, beto_u) = account(&url, &format!("vbeto{tag}")).await;
    send(&mut ana, ClientMsg::CreateGuild { name: "Voz de prueba".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g) = recv_until(&mut ana, "GuildAdded", |m| matches!(m, ServerMsg::GuildAdded(_))).await
    else {
        unreachable!()
    };
    let vc = g.channels.iter().find(|c| c.kind == ChannelKind::Voice).expect("el servidor nuevo no trae sala de voz").id;
    let text = g.channels.iter().find(|c| c.kind == ChannelKind::Text).unwrap().id;
    println!("✔ Servidor nuevo con #general y Sala de voz");
    send(&mut beto, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    recv_until(&mut beto, "GuildAdded", |m| matches!(m, ServerMsg::GuildAdded(_))).await;

    // Un canal de texto no sirve para voz
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: text }).await;
    recv_until(&mut ana, "error canal no de voz", |m| matches!(m, ServerMsg::Error { .. })).await;
    println!("✔ No se puede entrar a voz en un canal de texto");

    // Entrar los dos
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: vc }).await;
    let ServerMsg::VoiceReady { session: sa, key: ka, udp_port, .. } =
        recv_until(&mut ana, "VoiceReady Ana", |m| matches!(m, ServerMsg::VoiceReady { .. })).await
    else {
        unreachable!()
    };
    send(&mut beto, ClientMsg::VoiceJoin { channel_id: vc }).await;
    let ServerMsg::VoiceReady { session: sb, key: kb, .. } =
        recv_until(&mut beto, "VoiceReady Beto", |m| matches!(m, ServerMsg::VoiceReady { .. })).await
    else {
        unreachable!()
    };
    recv_until(&mut ana, "VoiceMembers con 2", |m| matches!(m, ServerMsg::VoiceMembers { members, .. } if members.len() == 2))
        .await;
    println!("✔ Ana y Beto en la Sala de voz (Ana ve a los dos)");
    let ca = Crypt::new(&voice::parse_key_hex(&ka).unwrap());
    let cb = Crypt::new(&voice::parse_key_hex(&kb).unwrap());
    let (mut ctr_a, mut ctr_b) = (0u64, 0u64);

    // Beto prueba UDP
    let host = host_of(&url);
    let sock = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    sock.connect((host.as_str(), udp_port)).await.unwrap();
    let t = Instant::now();
    sock.send(&cb.seal_c2s(KIND_PING, sb, ctr_b, &[1, 2, 3, 4])).await.unwrap();
    ctr_b += 1;
    let udp_ok = match udp_packet(&sock, Duration::from_secs(3)).await.and_then(|p| cb.open_s2c(&p)) {
        Some((KIND_PING, _, body)) if body == [1, 2, 3, 4] => {
            println!("✔ UDP llega al servidor y vuelve ({:.1} ms)", t.elapsed().as_secs_f64() * 1000.0);
            true
        }
        _ => {
            println!("⚠ UDP bloqueado en el puerto {udp_port}: se probará el respaldo por WebSocket");
            false
        }
    };
    if udp_ok {
        send(&mut beto, ClientMsg::VoiceTransport { udp: true }).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // Ana habla (por WebSocket) → Beto lo recibe (por UDP si se pudo)
    let t = Instant::now();
    send_bin(&mut ana, ca.seal_c2s(KIND_AUDIO, sa, ctr_a, &voice::audio_c2s(1, FLAG_SPEAKING, b"hola-opus"))).await;
    let first_pkt_ctr = ctr_a;
    ctr_a += 1;
    let got = if udp_ok {
        udp_packet(&sock, Duration::from_secs(3)).await
    } else {
        ws_packet(&mut beto, Duration::from_secs(3)).await
    }
    .expect("Beto no recibió el audio de Ana");
    let (_, _, body) = cb.open_s2c(&got).expect("Beto no pudo descifrar");
    let (sender, seq, flags, opus) = voice::parse_audio_s2c(&body).unwrap();
    assert_eq!((sender as i64, seq, flags, opus), (ana_u.id, 1, FLAG_SPEAKING, &b"hola-opus"[..]));
    println!(
        "✔ Audio de Ana → Beto por {} ({:.1} ms)",
        if udp_ok { "UDP" } else { "WebSocket" },
        t.elapsed().as_secs_f64() * 1000.0
    );

    // Beto habla → Ana (que no tiene UDP) lo recibe por WebSocket
    let pkt = cb.seal_c2s(KIND_AUDIO, sb, ctr_b, &voice::audio_c2s(7, FLAG_SPEAKING, b"epa"));
    ctr_b += 1;
    if udp_ok {
        sock.send(&pkt).await.unwrap();
    } else {
        send_bin(&mut beto, pkt).await;
    }
    let got = ws_packet(&mut ana, Duration::from_secs(3)).await.expect("Ana no recibió el audio de Beto");
    let (_, _, body) = ca.open_s2c(&got).unwrap();
    assert_eq!(voice::parse_audio_s2c(&body).unwrap().0 as i64, beto_u.id);
    println!("✔ Audio de Beto → Ana por WebSocket (respaldo)");

    async fn beto_receives(udp_ok: bool, sock: &UdpSocket, beto: &mut Ws) -> bool {
        if udp_ok {
            udp_packet(sock, Duration::from_millis(500)).await.is_some()
        } else {
            ws_packet(beto, Duration::from_millis(500)).await.is_some()
        }
    }

    // Repetir un paquete viejo no sirve
    send_bin(&mut ana, ca.seal_c2s(KIND_AUDIO, sa, first_pkt_ctr, &voice::audio_c2s(1, 0, b"otra-vez"))).await;
    assert!(!beto_receives(udp_ok, &sock, &mut beto).await, "se aceptó un paquete repetido");
    // Un paquete alterado tampoco
    let mut bad = ca.seal_c2s(KIND_AUDIO, sa, ctr_a, &voice::audio_c2s(2, 0, b"alterado"));
    ctr_a += 1;
    *bad.last_mut().unwrap() ^= 0x55;
    send_bin(&mut ana, bad).await;
    assert!(!beto_receives(udp_ok, &sock, &mut beto).await, "se aceptó un paquete alterado");
    println!("✔ Paquetes repetidos o alterados se descartan");

    // Silenciada: no se reenvía
    send(&mut ana, ClientMsg::VoiceSet { muted: true, deafened: false }).await;
    recv_until(&mut beto, "Ana silenciada", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.iter().any(|v| v.user.id == ana_u.id && v.muted))
    })
    .await;
    send_bin(&mut ana, ca.seal_c2s(KIND_AUDIO, sa, ctr_a, &voice::audio_c2s(3, FLAG_SPEAKING, b"x"))).await;
    ctr_a += 1;
    assert!(!beto_receives(udp_ok, &sock, &mut beto).await, "llegó audio de alguien silenciado");
    println!("✔ Silenciar funciona (y Beto ve el ícono)");

    // Ensordecido: no recibe
    send(&mut ana, ClientMsg::VoiceSet { muted: false, deafened: false }).await;
    send(&mut beto, ClientMsg::VoiceSet { muted: false, deafened: true }).await;
    recv_until(&mut ana, "Beto ensordecido", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.iter().any(|v| v.user.id == beto_u.id && v.deafened))
    })
    .await;
    send_bin(&mut ana, ca.seal_c2s(KIND_AUDIO, sa, ctr_a, &voice::audio_c2s(4, FLAG_SPEAKING, b"y"))).await;
    assert!(!beto_receives(udp_ok, &sock, &mut beto).await, "un ensordecido recibió audio");
    println!("✔ Ensordecer funciona");

    // Alguien que se conecta después ve quién está en voz
    let (mut carla, _) = account(&url, &format!("vcarla{tag}")).await;
    send(&mut carla, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    recv_until(&mut carla, "VoiceMembers al unirse", |m| {
        matches!(m, ServerMsg::VoiceMembers { channel_id, members } if *channel_id == vc && members.len() == 2)
    })
    .await;
    println!("✔ Quien entra al servidor ve quién está en la voz");

    // Colgar
    send(&mut ana, ClientMsg::VoiceLeave).await;
    recv_until(&mut beto, "Ana salió", |m| matches!(m, ServerMsg::VoiceMembers { members, .. } if members.len() == 1))
        .await;
    // Cerrar el WebSocket saca de la voz
    beto.close(None).await.unwrap();
    recv_until(&mut carla, "Beto desconectado sale de la voz", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.is_empty())
    })
    .await;
    println!("✔ Colgar y desconectarse sacan de la sala");

    println!("\nVOZ: TODO BIEN ✅{}", if udp_ok { "" } else { " (sin UDP en esta red)" });
}
