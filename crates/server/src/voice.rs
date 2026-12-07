//! Voz y video: un SFU mínimo. El servidor NO decodifica nada (casi no gasta
//! CPU): descifra cada paquete, comprueba que sea auténtico y nuevo, y lo
//! reenvía a los demás de la sala, cifrado con la llave de cada destinatario.
//! Va por UDP si la app de destino lo recibe bien; si no, por su WebSocket.

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::extract::ws::Message as WsMsg;
use tokio::net::UdpSocket;
use trokiu_proto::{
    Id, User, VoiceMember,
    voice::{self, Crypt, KIND_AUDIO, KIND_PING, KIND_SCREEN_AUDIO, KIND_VIDEO, STREAM_SCREEN},
};

use crate::{db, hub::Tx};

/// Si no llega nada por UDP de esa app en este tiempo, se le manda por WebSocket.
const UDP_FRESH: Duration = Duration::from_secs(10);

/// A quién le importa una sala: a un servidor entero o a los dos de un privado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope {
    Guild(Id),
    Dm(Id, Id),
    /// Grupo de mensajes privados (el canal).
    Group(Id),
}

struct Sess {
    user: User,
    conn: u64,
    channel: Id,
    scope: Scope,
    crypt: Arc<Crypt>,
    ws: Tx,
    udp_addr: Option<SocketAddr>,
    udp_last: Option<Instant>,
    /// La app confirmó que le llegan nuestros paquetes UDP.
    client_udp_ok: bool,
    /// Último contador aceptado (anti-repetición).
    recv_ctr: Option<u64>,
    send_ctr: u64,
    muted: bool,
    deafened: bool,
    camera: bool,
    screen: bool,
    /// Silenciado / ensordecido por un moderador (o sin permiso para hablar).
    server_mute: bool,
    server_deaf: bool,
    since: i64,
    /// Pantallas que quiere ver (None = app vieja: recibe todas).
    watch: Option<HashSet<u32>>,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<u32, Sess>,
    by_user: HashMap<Id, u32>,
    /// Movidos por un moderador: pueden entrar a ese canal aunque esté lleno.
    moves: HashMap<Id, Id>,
}

pub struct Voice {
    inner: Mutex<Inner>,
    udp: OnceLock<Arc<UdpSocket>>,
    pub udp_port: u16,
}

pub struct Replaced {
    pub channel: Id,
    pub scope: Scope,
    pub ws: Tx,
    pub same_conn: bool,
}

pub struct Joined {
    pub session: u32,
    pub key: [u8; 32],
    pub replaced: Option<Replaced>,
}

enum Dest {
    Udp(SocketAddr),
    Ws(Tx),
}

impl Voice {
    pub fn new(udp_port: u16) -> Self {
        Self { inner: Mutex::new(Inner::default()), udp: OnceLock::new(), udp_port }
    }

    pub fn set_socket(&self, sock: Arc<UdpSocket>) {
        let _ = self.udp.set(sock);
    }

    fn remove_user(inner: &mut Inner, user: Id) -> Option<Sess> {
        let sid = inner.by_user.remove(&user)?;
        inner.sessions.remove(&sid)
    }

    /// Entra a una sala de voz (si ya estaba en otra, lo saca de allí).
    pub fn join(&self, user: &User, conn: u64, channel: Id, scope: Scope, ws: Tx, server: (bool, bool)) -> Joined {
        let key: [u8; 32] = db::random_bytes();
        let mut inner = self.inner.lock().unwrap();
        let replaced = Self::remove_user(&mut inner, user.id).map(|old| Replaced {
            channel: old.channel,
            scope: old.scope,
            ws: old.ws,
            same_conn: old.conn == conn,
        });
        let session = loop {
            let s = u32::from_be_bytes(db::random_bytes());
            if s != 0 && !inner.sessions.contains_key(&s) {
                break s;
            }
        };
        inner.sessions.insert(
            session,
            Sess {
                user: User::new(user.id, user.username.clone()),
                conn,
                channel,
                scope,
                crypt: Arc::new(Crypt::new(&key)),
                ws,
                udp_addr: None,
                udp_last: None,
                client_udp_ok: false,
                recv_ctr: None,
                send_ctr: 0,
                muted: false,
                deafened: false,
                camera: false,
                screen: false,
                server_mute: server.0,
                server_deaf: server.1,
                since: db::now_ms(),
                watch: None,
            },
        );
        inner.by_user.insert(user.id, session);
        Joined { session, key, replaced }
    }

    /// Sale de la voz. Devuelve (sala, alcance) para avisar a los demás.
    pub fn leave(&self, user: Id) -> Option<(Id, Scope)> {
        let mut inner = self.inner.lock().unwrap();
        Self::remove_user(&mut inner, user).map(|s| (s.channel, s.scope))
    }

    /// Como `leave`, pero solo si la sesión es de esa conexión (al cerrarse el WebSocket).
    pub fn leave_conn(&self, user: Id, conn: u64) -> Option<(Id, Scope)> {
        let mut inner = self.inner.lock().unwrap();
        let sid = *inner.by_user.get(&user)?;
        if inner.sessions.get(&sid)?.conn != conn {
            return None;
        }
        Self::remove_user(&mut inner, user).map(|s| (s.channel, s.scope))
    }

    /// Saca a todos de una sala (se borró el canal). Devuelve sus WebSockets.
    pub fn clear_channel(&self, channel: Id) -> Vec<Tx> {
        let mut inner = self.inner.lock().unwrap();
        let users: Vec<Id> = inner.sessions.values().filter(|s| s.channel == channel).map(|s| s.user.id).collect();
        users.into_iter().filter_map(|u| Self::remove_user(&mut inner, u)).map(|s| s.ws).collect()
    }

    /// Saca a un usuario si está en una sala de ese servidor (lo expulsaron o salió).
    pub fn leave_guild(&self, user: Id, guild: Id) -> Option<(Id, Scope, Tx)> {
        let mut inner = self.inner.lock().unwrap();
        let sid = *inner.by_user.get(&user)?;
        if inner.sessions.get(&sid)?.scope != Scope::Guild(guild) {
            return None;
        }
        Self::remove_user(&mut inner, user).map(|s| (s.channel, s.scope, s.ws))
    }

    pub fn set_state(&self, user: Id, muted: bool, deafened: bool) -> Option<(Id, Scope)> {
        let mut inner = self.inner.lock().unwrap();
        let sid = *inner.by_user.get(&user)?;
        let s = inner.sessions.get_mut(&sid)?;
        s.muted = muted || deafened;
        s.deafened = deafened;
        Some((s.channel, s.scope))
    }

    pub fn set_video(&self, user: Id, camera: bool, screen: bool) -> Option<(Id, Scope)> {
        let mut inner = self.inner.lock().unwrap();
        let sid = *inner.by_user.get(&user)?;
        let s = inner.sessions.get_mut(&sid)?;
        s.camera = camera;
        s.screen = screen;
        Some((s.channel, s.scope))
    }


    /// Silencio / sordera de servidor en vivo. Devuelve la sala para avisar.
    pub fn set_server(&self, user: Id, mute: bool, deaf: bool) -> Option<(Id, Scope)> {
        let mut inner = self.inner.lock().unwrap();
        let sid = *inner.by_user.get(&user)?;
        let s = inner.sessions.get_mut(&sid)?;
        s.server_mute = mute;
        s.server_deaf = deaf;
        Some((s.channel, s.scope))
    }

    /// Dónde está alguien ahora.
    pub fn where_is(&self, user: Id) -> Option<(Id, Scope)> {
        let inner = self.inner.lock().unwrap();
        let s = inner.sessions.get(inner.by_user.get(&user)?)?;
        Some((s.channel, s.scope))
    }

    pub fn count(&self, channel: Id) -> usize {
        self.inner.lock().unwrap().sessions.values().filter(|s| s.channel == channel).count()
    }

    /// Lo sacan de la voz (un moderador). Devuelve (sala, alcance, su WebSocket).
    pub fn kick(&self, user: Id) -> Option<(Id, Scope, Tx)> {
        let mut inner = self.inner.lock().unwrap();
        Self::remove_user(&mut inner, user).map(|s| (s.channel, s.scope, s.ws))
    }

    /// Un moderador lo mueve: le avisa por su WebSocket y le deja entrar al destino.
    pub fn allow_move(&self, user: Id, channel: Id) -> Option<Tx> {
        let mut inner = self.inner.lock().unwrap();
        let ws = inner.sessions.get(inner.by_user.get(&user)?)?.ws.clone();
        inner.moves.insert(user, channel);
        Some(ws)
    }

    /// ¿Lo movieron a este canal? (se usa una vez)
    pub fn take_move(&self, user: Id, channel: Id) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.moves.get(&user) == Some(&channel) {
            inner.moves.remove(&user);
            return true;
        }
        false
    }

    /// Empieza o deja de ver la pantalla de alguien (y pasa a "solo lo que elijo").
    pub fn set_watch(&self, user: Id, target: Id, on: bool) {
        let mut inner = self.inner.lock().unwrap();
        let Some(sid) = inner.by_user.get(&user).copied() else { return };
        if let Some(s) = inner.sessions.get_mut(&sid) {
            let set = s.watch.get_or_insert_with(HashSet::new);
            if on {
                set.insert(target as u32);
            } else {
                set.remove(&(target as u32));
            }
        }
    }
    pub fn set_transport(&self, user: Id, udp: bool) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(sid) = inner.by_user.get(&user).copied() {
            if let Some(s) = inner.sessions.get_mut(&sid) {
                s.client_udp_ok = udp;
            }
        }
    }

    /// WebSocket de alguien que está en la misma sala que `asker`.
    pub fn peer_ws(&self, asker: Id, target: Id) -> Option<Tx> {
        let inner = self.inner.lock().unwrap();
        let a = inner.sessions.get(inner.by_user.get(&asker)?)?;
        let t = inner.sessions.get(inner.by_user.get(&target)?)?;
        (a.channel == t.channel).then(|| t.ws.clone())
    }

    pub fn members(&self, channel: Id) -> Vec<VoiceMember> {
        let inner = self.inner.lock().unwrap();
        let mut list: Vec<VoiceMember> = inner
            .sessions
            .values()
            .filter(|s| s.channel == channel)
            .map(|s| VoiceMember {
                user: s.user.clone(),
                muted: s.muted,
                deafened: s.deafened,
                camera: s.camera,
                screen: s.screen,
                server_mute: s.server_mute,
                server_deaf: s.server_deaf,
                since: s.since,
            })
            .collect();
        list.sort_by(|a, b| a.user.username.to_lowercase().cmp(&b.user.username.to_lowercase()));
        list
    }

    /// Salas con gente que le interesan a `user` (foto inicial al conectarse).
    pub fn active_channels(&self, user: Id, guilds: &[Id], groups: &[Id]) -> Vec<Id> {
        let inner = self.inner.lock().unwrap();
        let mut chans: Vec<Id> = inner
            .sessions
            .values()
            .filter(|s| match s.scope {
                Scope::Guild(g) => guilds.contains(&g),
                Scope::Dm(a, b) => a == user || b == user,
                Scope::Group(c) => groups.contains(&c),
            })
            .map(|s| s.channel)
            .collect();
        chans.sort_unstable();
        chans.dedup();
        chans
    }

    pub fn stats(&self) -> usize {
        self.inner.lock().unwrap().sessions.len()
    }

    /// Un paquete de una app. `from` = dirección UDP (None si llegó por WebSocket);
    /// `ws_user` = dueño del WebSocket por el que llegó.
    pub fn handle_packet(&self, pkt: &[u8], from: Option<SocketAddr>, ws_user: Option<Id>) {
        let Some(head) = voice::parse_c2s(pkt) else { return };
        let mut out: Vec<(Arc<Crypt>, u64, Dest, u8, Arc<Vec<u8>>)> = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap();
            let (kind, body, channel, sender) = {
                let Some(s) = inner.sessions.get_mut(&head.session) else { return };
                if ws_user.is_some_and(|u| u != s.user.id) {
                    return;
                }
                let Some((h, body)) = s.crypt.open_c2s(pkt) else { return };
                if s.recv_ctr.is_some_and(|last| h.ctr <= last) {
                    return; // repetido o atrasado
                }
                s.recv_ctr = Some(h.ctr);
                if let Some(addr) = from {
                    s.udp_addr = Some(addr);
                    s.udp_last = Some(Instant::now());
                }
                match h.kind {
                    KIND_PING => {
                        let ctr = s.send_ctr;
                        s.send_ctr += 1;
                        let dest = match from {
                            Some(a) => Dest::Udp(a),
                            None => Dest::Ws(s.ws.clone()),
                        };
                        out.push((s.crypt.clone(), ctr, dest, KIND_PING, Arc::new(body)));
                        (KIND_PING, Vec::new(), 0, 0)
                    }
                    KIND_AUDIO if !s.muted && !s.server_mute && voice::parse_audio_c2s(&body).is_some() => {
                        (KIND_AUDIO, body, s.channel, s.user.id as u32)
                    }
                    KIND_VIDEO if (s.camera || s.screen) && body.len() >= voice::VIDEO_HEADER => {
                        (KIND_VIDEO, body, s.channel, s.user.id as u32)
                    }
                    KIND_SCREEN_AUDIO if s.screen && voice::parse_audio_c2s(&body).is_some() => {
                        (KIND_SCREEN_AUDIO, body, s.channel, s.user.id as u32)
                    }
                    _ => return,
                }
            };
            if kind != KIND_PING {
                let fwd = Arc::new(voice::audio_s2c_from_c2s(sender, &body));
                for (sid, r) in inner.sessions.iter_mut() {
                    // Ensordecido: no recibe audio (el video sí)
                    let audio = kind == KIND_AUDIO || kind == KIND_SCREEN_AUDIO;
                    if *sid == head.session || r.channel != channel || (audio && (r.deafened || r.server_deaf)) {
                        continue;
                    }
                    // Pantalla (imagen y sonido): solo a quien eligió verla
                    let is_screen = kind == KIND_SCREEN_AUDIO || (kind == KIND_VIDEO && body.first() == Some(&STREAM_SCREEN));
                    if is_screen && r.watch.as_ref().is_some_and(|w| !w.contains(&sender)) {
                        continue;
                    }
                    let ctr = r.send_ctr;
                    r.send_ctr += 1;
                    let udp_ok = r.client_udp_ok && r.udp_last.is_some_and(|t| t.elapsed() < UDP_FRESH);
                    let dest = match (udp_ok, r.udp_addr) {
                        (true, Some(a)) => Dest::Udp(a),
                        _ => Dest::Ws(r.ws.clone()),
                    };
                    out.push((r.crypt.clone(), ctr, dest, kind, fwd.clone()));
                }
            }
        }
        // Cifrar y enviar fuera del candado.
        for (crypt, ctr, dest, kind, body) in out {
            let pkt = crypt.seal_s2c(kind, ctr, &body);
            match dest {
                Dest::Udp(addr) => {
                    if let Some(sock) = self.udp.get() {
                        let _ = sock.try_send_to(&pkt, addr);
                    }
                }
                Dest::Ws(tx) => {
                    let _ = tx.try_send(WsMsg::Binary(pkt.into()));
                }
            }
        }
    }
}

/// Bucle del socket UDP de voz.
pub async fn serve_udp(voice: &Voice, sock: Arc<UdpSocket>) {
    let mut buf = [0u8; 1500];
    loop {
        match sock.recv_from(&mut buf).await {
            Ok((n, from)) => voice.handle_packet(&buf[..n], Some(from), None),
            Err(e) => {
                tracing::warn!("UDP de voz: {e}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}
