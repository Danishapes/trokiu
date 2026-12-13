//! Silenciar por un tiempo (canales, privados y servidores) e ignorar @everyone.
//! Todo queda en la configuración de este equipo; un reloj quita los silencios vencidos.

use super::*;

/// Opciones del submenú: (minutos, texto). 0 = hasta que lo vuelvas a activar.
pub(super) const MUTE_TIMES: &[(i64, &str)] = &[
    (15, "Durante 15 minutos"),
    (60, "Durante 1 hora"),
    (180, "Durante 3 horas"),
    (480, "Durante 8 horas"),
    (1440, "Durante 24 horas"),
    (0, "Hasta que lo vuelva a activar"),
];

thread_local! {
    static CLOCK: Timer = Timer::default();
}

/// "hasta las 18:30" / "hasta mañana a las 9:00" / "" si no vence.
pub(super) fn until_text(until: i64) -> String {
    if until <= 0 {
        return String::new();
    }
    let Some(t) = Local.timestamp_millis_opt(until).single() else { return String::new() };
    let today = Local::now().date_naive();
    if t.date_naive() == today {
        format!("hasta las {}", t.format("%H:%M"))
    } else {
        format!("hasta mañana a las {}", t.format("%H:%M"))
    }
}

impl State {
    /// Arranca el reloj que quita los silencios vencidos (cada 30 s).
    pub(super) fn start_mute_clock(&mut self) {
        CLOCK.with(|t| {
            if !t.running() {
                t.start(TimerMode::Repeated, Duration::from_secs(30), || {
                    with(|s| s.expire_mutes());
                });
            }
        });
        // Los que vencieron con la app cerrada
        self.expire_mutes();
    }

    fn after_mute_change(&mut self) {
        self.save_config();
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_header();
        self.refresh_guild_header();
        self.refresh_dms();
        self.refresh_badges();
    }

    pub fn mute_channel_for(&mut self, ch: Id, minutes: i64) {
        if !self.cfg.muted_channels.contains(&ch) {
            self.cfg.muted_channels.push(ch);
        }
        if minutes > 0 {
            self.cfg.mute_until.insert(ch, now_ms() + minutes * 60_000);
        } else {
            self.cfg.mute_until.remove(&ch);
        }
        let hint = until_text(self.cfg.mute_until.get(&ch).copied().unwrap_or(0));
        self.toast(if hint.is_empty() { "Silenciado: no te avisará".into() } else { format!("Silenciado {hint}") });
        self.after_mute_change();
    }

    pub fn unmute_channel(&mut self, ch: Id) {
        self.cfg.muted_channels.retain(|c| *c != ch);
        self.cfg.mute_until.remove(&ch);
        self.toast("Te volverá a avisar".into());
        self.after_mute_change();
    }

    pub fn mute_guild_for(&mut self, g: Id, minutes: i64) {
        let until = if minutes > 0 { now_ms() + minutes * 60_000 } else { 0 };
        self.cfg.muted_guilds.insert(g, until);
        let hint = until_text(until);
        self.toast(if hint.is_empty() { "Servidor silenciado".into() } else { format!("Servidor silenciado {hint}") });
        self.after_mute_change();
    }

    pub fn unmute_guild(&mut self, g: Id) {
        self.cfg.muted_guilds.remove(&g);
        self.toast("El servidor te volverá a avisar".into());
        self.after_mute_change();
    }

    pub(super) fn guild_muted(&self, g: Id) -> bool {
        self.cfg.muted_guilds.contains_key(&g)
    }

    pub fn toggle_no_everyone(&mut self, g: Id) {
        if self.cfg.no_everyone.contains(&g) {
            self.cfg.no_everyone.retain(|x| *x != g);
        } else {
            self.cfg.no_everyone.push(g);
        }
        self.save_config();
    }

    /// ¿Un @everyone/@here de este canal cuenta como mención?
    pub(super) fn everyone_counts(&self, channel: Id) -> bool {
        match self.channel_name(channel) {
            Some((_, _, Some(g))) => !self.cfg.no_everyone.contains(&g),
            _ => true,
        }
    }

    fn expire_mutes(&mut self) {
        let now = now_ms();
        let gone: Vec<Id> = self.cfg.mute_until.iter().filter(|(_, u)| **u <= now).map(|(c, _)| *c).collect();
        let guilds_before = self.cfg.muted_guilds.len();
        self.cfg.muted_guilds.retain(|_, u| *u == 0 || *u > now);
        if gone.is_empty() && guilds_before == self.cfg.muted_guilds.len() {
            return;
        }
        for c in gone {
            self.cfg.muted_channels.retain(|x| *x != c);
            self.cfg.mute_until.remove(&c);
        }
        self.after_mute_change();
    }
}

impl State {
    /// Quita un privado de la lista; vuelve solo cuando llega un mensaje nuevo.
    pub fn close_dm(&mut self, ch: Id) {
        let last = self.dms.iter().find(|d| d.channel_id == ch).map_or(0, |d| d.last_message);
        self.cfg.closed_dms.insert(ch, last);
        self.save_config();
        if self.current_dm == Some(ch) {
            self.open_dm(None);
        }
        self.refresh_dms();
        self.refresh_badges();
    }

    /// ¿Se ve en la lista? (cerrado y sin nada nuevo = no)
    pub(super) fn dm_visible(&self, d: &Dm) -> bool {
        self.current_dm == Some(d.channel_id)
            || self.cfg.closed_dms.get(&d.channel_id).is_none_or(|last| d.last_message > *last)
    }
}

impl State {
    pub fn toggle_no_role_mentions(&mut self, g: Id) {
        if self.cfg.no_role_mentions.contains(&g) {
            self.cfg.no_role_mentions.retain(|x| *x != g);
        } else {
            self.cfg.no_role_mentions.push(g);
        }
        self.save_config();
    }

    /// ¿Una mención de rol en este canal cuenta como mención?
    pub(super) fn role_mentions_count(&self, channel: Id) -> bool {
        match self.channel_name(channel) {
            Some((_, _, Some(g))) => !self.cfg.no_role_mentions.contains(&g),
            _ => true,
        }
    }
}
