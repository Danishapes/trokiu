//! Panel de la derecha de los privados (v0.9.8): el perfil completo de la otra
//! persona (banner, sobre mí, pronombres, desde cuándo y servidores en común),
//! con los efectos del tema como la tarjeta. Se pide en silencio al abrir el
//! privado: esa respuesta no abre la tarjeta.

use trokiu_proto::ProfileExtra;

use super::*;
use crate::Prefs as PrefsUi;

#[derive(Default)]
pub(super) struct DmPanel {
    /// Perfil pedido para el panel (todavía no llegó).
    pending: Option<Id>,
    /// Lo que se muestra: (persona, extra).
    shown: Option<(Id, ProfileExtra)>,
}

impl State {
    /// Al abrir un privado (de una persona, no de un grupo): pedir su perfil.
    pub(super) fn dm_panel_load(&mut self, channel: Option<Id>) {
        let user = channel.and_then(|c| self.dms.iter().find(|d| d.channel_id == c && d.group.is_none())).map(|d| d.user.id);
        let Some(user) = user else { return };
        if self.dm_panel.shown.as_ref().is_some_and(|(u, _)| *u == user) {
            return; // ya está pintado
        }
        self.dm_panel.shown = None;
        self.render_dm_panel();
        self.dm_panel.pending = Some(user);
        self.send(ClientMsg::Profile { user_id: user });
    }

    /// ¿Esta respuesta de perfil era para el panel? Si sí, la pinta y no abre la tarjeta.
    pub(super) fn dm_panel_take(&mut self, user: Id, created_at: i64, mutual: &[String], extra: &ProfileExtra) -> bool {
        if self.dm_panel.pending != Some(user) {
            return false;
        }
        self.dm_panel.pending = None;
        self.dm_panel.shown = Some((user, extra.clone()));
        if let Some(ui) = self.ui() {
            let g = ui.global::<PrefsUi>();
            g.set_dm_since(Local.timestamp_millis_opt(created_at).single().map(|t| util::fmt_date(t.date_naive())).unwrap_or_default().into());
            g.set_dm_days(((chrono::Utc::now().timestamp_millis() - created_at).max(0) / 86_400_000) as i32);
            g.set_dm_mutual(mutual.join(" · ").into());
        }
        self.render_dm_panel();
        true
    }

    /// Banner, color, sobre mí y pronombres del panel.
    pub(super) fn render_dm_panel(&self) {
        let Some(ui) = self.ui() else { return };
        let g = ui.global::<PrefsUi>();
        let p = self.dm_panel.shown.as_ref().map(|(_, p)| p);
        let banner = p.and_then(|p| p.banner.as_deref()).and_then(|b| self.image(b, "", Kind::Thumb));
        g.set_dm_has_banner(banner.is_some());
        g.set_dm_banner(banner.unwrap_or_default());
        g.set_dm_has_accent(p.is_some_and(|p| p.accent.is_some()));
        g.set_dm_accent(prefs::rgb(p.and_then(|p| p.accent).unwrap_or(0)));
        g.set_dm_bio(p.map(|p| p.bio.as_str()).unwrap_or("").into());
        g.set_dm_pronouns(p.map(|p| p.pronouns.as_str()).unwrap_or("").into());
        g.set_dm_loaded(p.is_some());
    }

    /// Llegó una imagen: si es el banner del panel, se repinta.
    pub(super) fn dm_panel_image(&self, id: &str) {
        if self.dm_panel.shown.as_ref().and_then(|(_, p)| p.banner.as_deref()) == Some(id) {
            self.render_dm_panel();
        }
    }
}
