//! Quién está conectado, con qué estado, y cómo enviarle mensajes.
//! Cada mensaje se convierte a JSON una sola vez y se comparte (sin copias)
//! entre todos los que lo reciben.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use axum::extract::ws::{Message as WsMsg, Utf8Bytes};
use tokio::sync::mpsc;
use trokiu_proto::{Id, ServerMsg, Status};

/// Cola de salida de una conexión: texto (JSON) o binario (voz y video).
pub type Tx = mpsc::Sender<WsMsg>;

#[derive(Default)]
pub struct Hub {
    next: AtomicU64,
    conns: Mutex<HashMap<Id, Vec<(u64, Tx)>>>,
    /// Estado elegido por cada usuario conectado (en línea, ausente, …).
    prefs: Mutex<HashMap<Id, Status>>,
    /// "Jugando a …" de cada usuario conectado (no se guarda en la base).
    activities: Mutex<HashMap<Id, String>>,
    /// Último sonido de la mesa de sonidos de cada uno (anti-spam).
    sound_last: Mutex<HashMap<Id, std::time::Instant>>,
    /// Sesión (dispositivo) de cada conexión, para poder cerrarla desde otro.
    sessions: Mutex<HashMap<u64, String>>,
}

pub fn encode(msg: &ServerMsg) -> WsMsg {
    WsMsg::Text(Utf8Bytes::from(serde_json::to_string(msg).expect("ServerMsg siempre se puede serializar")))
}

impl Hub {
    /// Devuelve el id de la conexión y si es la primera de ese usuario (acaba de conectarse).
    pub fn add(&self, user: Id, tx: Tx, pref: Status) -> (u64, bool) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.prefs.lock().unwrap().insert(user, pref);
        let mut map = self.conns.lock().unwrap();
        let list = map.entry(user).or_default();
        list.push((id, tx));
        (id, list.len() == 1)
    }

    /// Devuelve si era su última conexión (ya no está en línea).
    pub fn remove(&self, user: Id, conn: u64) -> bool {
        self.sessions.lock().unwrap().remove(&conn);
        let mut map = self.conns.lock().unwrap();
        if let Some(list) = map.get_mut(&user) {
            list.retain(|(id, _)| *id != conn);
            if list.is_empty() {
                map.remove(&user);
                self.prefs.lock().unwrap().remove(&user);
                self.activities.lock().unwrap().remove(&user);
                return true;
            }
        }
        false
    }

    pub fn set_pref(&self, user: Id, status: Status) {
        self.prefs.lock().unwrap().insert(user, status);
    }

    /// Lo que ven los demás: invisible o desconectado = desconectado.
    pub fn visible(&self, user: Id) -> Status {
        if !self.conns.lock().unwrap().contains_key(&user) {
            return Status::Offline;
        }
        match self.prefs.lock().unwrap().get(&user).copied().unwrap_or_default() {
            Status::Invisible | Status::Offline => Status::Offline,
            s => s,
        }
    }

    pub fn is_online(&self, user: Id) -> bool {
        self.visible(user) != Status::Offline
    }

    /// Envía a todas las conexiones de esos usuarios. Si alguien va tan lento
    /// que su cola está llena, ese mensaje se le salta: nunca frena a los demás.
    pub fn send_to(&self, users: &[Id], msg: &ServerMsg) {
        let json = encode(msg);
        let map = self.conns.lock().unwrap();
        for user in users {
            if let Some(list) = map.get(user) {
                for (_, tx) in list {
                    let _ = tx.try_send(json.clone());
                }
            }
        }
    }

    /// A los demás dispositivos de esa persona (no a la conexión que lo pidió).
    pub fn send_user_except(&self, user: Id, skip: u64, msg: &ServerMsg) {
        let json = encode(msg);
        let map = self.conns.lock().unwrap();
        if let Some(list) = map.get(&user) {
            for (id, tx) in list {
                if *id != skip {
                    let _ = tx.try_send(json.clone());
                }
            }
        }
    }

    pub fn online(&self) -> (usize, usize) {
        let map = self.conns.lock().unwrap();
        (map.len(), map.values().map(Vec::len).sum())
    }
}

impl Hub {
    pub fn set_activity(&self, user: Id, text: Option<String>) {
        let mut a = self.activities.lock().unwrap();
        match text {
            Some(t) => a.insert(user, t),
            None => a.remove(&user),
        };
    }

    /// Lo que está jugando (solo si se ve en línea).
    pub fn activity(&self, user: Id) -> Option<String> {
        if !self.is_online(user) {
            return None;
        }
        self.activities.lock().unwrap().get(&user).cloned()
    }

    /// Un sonido cada 3 segundos por persona.
    pub fn sound_allowed(&self, user: Id) -> bool {
        let mut m = self.sound_last.lock().unwrap();
        let now = std::time::Instant::now();
        if m.get(&user).is_some_and(|t| now.duration_since(*t).as_secs_f32() < 3.0) {
            return false;
        }
        m.insert(user, now);
        true
    }
}

impl Hub {
    /// Cierra las demás conexiones de ese usuario (cerró sesión en los otros dispositivos).
    pub fn set_session(&self, conn: u64, session: String) {
        self.sessions.lock().unwrap().insert(conn, session);
    }

    /// Cierra las conexiones de ese dispositivo (le cerraron la sesión desde otro).
    pub fn kick_session(&self, user: Id, session: &str) {
        let sessions = self.sessions.lock().unwrap();
        let map = self.conns.lock().unwrap();
        for (id, tx) in map.get(&user).into_iter().flatten() {
            if sessions.get(id).is_some_and(|s| s == session) {
                let _ = tx.try_send(WsMsg::Close(None));
            }
        }
    }

    pub fn kick_others(&self, user: Id, keep: u64) {
        let map = self.conns.lock().unwrap();
        if let Some(list) = map.get(&user) {
            for (id, tx) in list {
                if *id != keep {
                    let _ = tx.try_send(WsMsg::Close(None));
                }
            }
        }
    }
}
