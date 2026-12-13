//! Ajustes que viajan con la cuenta: avisos por servidor, silencios (con su
//! duración) e ignorar @everyone. El servidor los guarda como JSON y los manda
//! al conectar; hasta recibirlos no se sube nada (para no pisar lo de otro equipo).

use super::*;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Default, PartialEq)]
struct Synced {
    #[serde(default)]
    guild_notify: HashMap<i64, u8>,
    #[serde(default)]
    muted_channels: Vec<i64>,
    #[serde(default)]
    mute_until: HashMap<i64, i64>,
    #[serde(default)]
    muted_guilds: HashMap<i64, i64>,
    #[serde(default)]
    no_everyone: Vec<i64>,
    #[serde(default)]
    no_role_mentions: Vec<i64>,
}

thread_local! {
    /// Ya llegaron los de la cuenta en esta conexión.
    static READY: Cell<bool> = const { Cell::new(false) };
    /// Lo último que se mandó o llegó (para no repetir).
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
}

impl State {
    fn synced_now(&self) -> String {
        let s = Synced {
            guild_notify: self.cfg.guild_notify.clone(),
            muted_channels: self.cfg.muted_channels.clone(),
            mute_until: self.cfg.mute_until.clone(),
            muted_guilds: self.cfg.muted_guilds.clone(),
            no_everyone: self.cfg.no_everyone.clone(),
            no_role_mentions: self.cfg.no_role_mentions.clone(),
        };
        serde_json::to_string(&s).unwrap_or_default()
    }

    /// Conexión nueva: esperar los de la cuenta antes de subir.
    pub(super) fn synced_reset(&self) {
        READY.with(|r| r.set(false));
    }

    /// Se guardó la configuración: si cambió algo de lo que viaja, se sube.
    pub(super) fn push_synced(&mut self) {
        if !READY.with(Cell::get) {
            return;
        }
        let data = self.synced_now();
        if LAST.with(|l| *l.borrow() == data) {
            return;
        }
        LAST.with(|l| *l.borrow_mut() = data.clone());
        self.send(ClientMsg::SaveSynced { data });
    }

    pub(super) fn on_synced(&mut self, data: String) {
        READY.with(|r| r.set(true));
        if data.trim().is_empty() {
            // La cuenta no tenía nada: se guardan los de este equipo
            return self.push_synced();
        }
        let Ok(s) = serde_json::from_str::<Synced>(&data) else { return };
        LAST.with(|l| *l.borrow_mut() = data);
        self.cfg.guild_notify = s.guild_notify;
        self.cfg.muted_channels = s.muted_channels;
        self.cfg.mute_until = s.mute_until;
        self.cfg.muted_guilds = s.muted_guilds;
        self.cfg.no_everyone = s.no_everyone;
        self.cfg.no_role_mentions = s.no_role_mentions;
        self.save_config();
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_header();
        self.refresh_guild_header();
        self.refresh_dms();
        self.refresh_badges();
    }
}
