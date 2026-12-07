//! v0.9.4: ajustes que viven en el servidor (privacidad, perfil completo,
//! foto por servidor, dispositivos) y emojis de servidores donde no estás.

use trokiu_proto::{Emoji, Privacy, ProfileExtra, SessionInfo};

use super::*;
use crate::{Prefs as PrefsUi, SessionItem};

/// Colores de perfil (el mismo orden que `ProfileColors` en settings/profile.slint).
const ACCENTS: [u32; 12] =
    [0xff7a45, 0xff4d6d, 0xe83a5a, 0xb45cff, 0x7b5cff, 0x4a90ff, 0x36c2ff, 0x22c79a, 0x4cc46a, 0xf2b632, 0xff7eb3, 0x6e7280];

pub(super) fn rgb(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// "hace 5 minutos", "hace 3 días"…
fn ago(ms: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let s = (now - ms).max(0) / 1000;
    match s {
        0..=89 => "hace un momento".into(),
        90..=3599 => format!("hace {} minutos", s / 60),
        3600..=7199 => "hace una hora".into(),
        7200..=86399 => format!("hace {} horas", s / 3600),
        86400..=172799 => "ayer".into(),
        _ => format!("hace {} días", s / 86400),
    }
}

pub(super) struct Prefs {
    pub privacy: Privacy,
    /// Mi perfil completo tal como está guardado.
    pub mine: ProfileExtra,
    /// Perfil completo de quien está abierto en la tarjeta.
    pub shown: Option<(Id, ProfileExtra)>,
    /// Emojis de servidores donde no estoy (llegan por id).
    pub emojis: HashMap<Id, Emoji>,
    /// Emojis pedidos al servidor que todavía no llegan.
    asked: RefCell<HashSet<Id>>,
    /// Servidores del combo de "foto por servidor" (en orden).
    guild_ids: Vec<Id>,
    m_sessions: Rc<VecModel<SessionItem>>,
}

impl Prefs {
    pub fn new() -> Self {
        Self {
            privacy: Privacy::default(),
            mine: ProfileExtra::default(),
            shown: None,
            emojis: HashMap::new(),
            asked: RefCell::new(HashSet::new()),
            guild_ids: Vec::new(),
            m_sessions: model(),
        }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<PrefsUi>().set_sessions(ModelRc::from(self.m_sessions.clone()));
    }
}

impl State {
    // ---------- privacidad ----------

    pub(super) fn on_my_privacy(&mut self, p: Privacy) {
        self.prefs.privacy = p;
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_dm_servers(p.dm_from_servers);
            ui.global::<PrefsUi>().set_friend_req(p.friend_requests as i32);
        }
    }

    pub fn set_privacy(&mut self, dm_from_servers: bool, friend_requests: i32) {
        self.send(ClientMsg::SetPrivacy(Privacy { dm_from_servers, friend_requests: friend_requests.clamp(0, 2) as u8 }));
    }

    // ---------- mi perfil completo ----------

    pub(super) fn on_my_profile(&mut self, p: ProfileExtra) {
        self.prefs.mine = p;
        self.render_my_profile(true);
    }

    /// `drafts`: también reemplaza lo que se está escribiendo (al llegar del servidor).
    fn render_my_profile(&self, drafts: bool) {
        let Some(ui) = self.ui() else { return };
        let p = &self.prefs.mine;
        let g = ui.global::<PrefsUi>();
        if drafts {
            g.set_bio_draft(p.bio.as_str().into());
            g.set_pronouns_draft(p.pronouns.as_str().into());
            g.set_about_dirty(false);
        }
        let banner = p.banner.as_deref().and_then(|b| self.image(b, "", Kind::Thumb));
        g.set_has_banner(p.banner.is_some());
        g.set_banner(banner.unwrap_or_default());
        g.set_accent(p.accent.and_then(|a| ACCENTS.iter().position(|x| *x == a)).map(|i| i as i32).unwrap_or(-1));
        g.set_accent_color(rgb(p.accent.unwrap_or(0)));
    }

    /// Lo que se manda al guardar: lo guardado con un cambio encima.
    fn send_profile(&self, f: impl FnOnce(&mut ProfileExtra)) {
        let mut p = self.prefs.mine.clone();
        f(&mut p);
        self.send(ClientMsg::SetProfileExtra(p));
    }

    pub fn about_edited(&mut self) {
        let Some(ui) = self.ui() else { return };
        let g = ui.global::<PrefsUi>();
        let dirty = g.get_bio_draft().as_str() != self.prefs.mine.bio || g.get_pronouns_draft().as_str() != self.prefs.mine.pronouns;
        g.set_about_dirty(dirty);
    }

    pub fn save_about(&mut self) {
        let Some(ui) = self.ui() else { return };
        let g = ui.global::<PrefsUi>();
        let (bio, pronouns) = (g.get_bio_draft().trim().to_string(), g.get_pronouns_draft().trim().to_string());
        if bio.chars().count() > proto::MAX_BIO_CHARS {
            self.toast(format!("El \"sobre mí\" puede tener hasta {} caracteres", proto::MAX_BIO_CHARS));
            return;
        }
        self.send_profile(|p| {
            p.bio = bio;
            p.pronouns = pronouns;
        });
        self.toast("¡Perfil guardado!".into());
    }

    pub fn set_accent(&mut self, index: i32) {
        let accent = usize::try_from(index).ok().and_then(|i| ACCENTS.get(i)).copied();
        self.send_profile(|p| p.accent = accent);
    }

    pub fn pick_banner(&mut self) {
        self.upload_image("el banner", |s, id| {
            s.send_profile(|p| p.banner = Some(id));
            s.toast("¡Banner actualizado!".into());
        });
    }

    pub fn clear_banner(&mut self) {
        self.send_profile(|p| p.banner = None);
    }

    /// Elegir una imagen, subirla y hacer algo con su id.
    fn upload_image(&mut self, what: &str, then: fn(&mut State, String)) {
        let Some(token) = self.token.clone() else { return };
        let Some(path) = pick_file(true) else { return };
        let base = self.http.base();
        self.toast(format!("Subiendo {what}…"));
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) if att.kind == AttachKind::Image => then(s, att.id),
                    Ok(_) => s.toast("Eso no es una imagen".into()),
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    // ---------- perfil de otra persona (tarjeta) ----------

    pub(super) fn on_profile_extra(&mut self, user: Id, extra: ProfileExtra) {
        self.prefs.shown = Some((user, extra));
        self.render_card_extra();
    }

    fn render_card_extra(&self) {
        let (Some(ui), Some((_, p))) = (self.ui(), self.prefs.shown.as_ref()) else { return };
        let g = ui.global::<PrefsUi>();
        let banner = p.banner.as_deref().and_then(|b| self.image(b, "", Kind::Thumb));
        g.set_card_has_banner(p.banner.is_some());
        g.set_card_banner(banner.unwrap_or_default());
        g.set_card_has_accent(p.accent.is_some());
        g.set_card_accent(rgb(p.accent.unwrap_or(0)));
        g.set_card_bio(p.bio.as_str().into());
        g.set_card_pronouns(p.pronouns.as_str().into());
    }

    /// Llegó una imagen: si es un banner que se está mostrando, se repinta.
    pub(super) fn prefs_image_loaded(&self, id: &str) {
        self.dm_panel_image(id);
        if self.prefs.mine.banner.as_deref() == Some(id) {
            self.render_my_profile(false);
        }
        if self.prefs.shown.as_ref().and_then(|(_, p)| p.banner.as_deref()) == Some(id) {
            self.render_card_extra();
        }
        let profile_tab = self.ui().is_some_and(|ui| ui.global::<AppState>().get_settings_open() && ui.global::<AppState>().get_settings_tab() == 0);
        if profile_tab {
            self.render_guild_avatar();
        }
    }

    // ---------- foto por servidor ----------

    /// Mi foto en un servidor (si puse una distinta).
    pub(super) fn guild_avatar(&self, guild: Id, user: Id) -> Option<(Image, bool)> {
        let file = self.members.get(&guild)?.iter().find(|m| m.user.id == user)?.avatar.as_deref()?;
        self.image(file, "", Kind::Avatar).map(|i| (i, true))
    }

    pub(super) fn render_guild_avatar(&self) {
        let Some(ui) = self.ui() else { return };
        let g = ui.global::<PrefsUi>();
        let names: Vec<SharedString> = self.guilds.iter().map(|g| g.name.as_str().into()).collect();
        g.set_guild_names(ModelRc::new(VecModel::from(names)));
        let i = (g.get_guild_index().max(0) as usize).min(self.guilds.len().saturating_sub(1));
        g.set_guild_index(i as i32);
        let me = self.me_id().unwrap_or(0);
        match self.guilds.get(i).and_then(|gd| self.guild_avatar(gd.id, me)) {
            Some((img, _)) => {
                g.set_guild_avatar(img);
                g.set_has_guild_avatar(true);
            }
            None => {
                g.set_guild_avatar(Image::default());
                g.set_has_guild_avatar(false);
            }
        }
    }

    pub fn guild_changed(&mut self, index: i32) {
        // Para saber si ya tengo una foto ahí hacen falta los miembros
        if let Some(gid) = self.guilds.get(index.max(0) as usize).map(|g| g.id) {
            if !self.members.contains_key(&gid) {
                self.send(ClientMsg::Members { guild_id: gid });
            }
        }
        self.render_guild_avatar();
    }

    fn picked_guild(&self) -> Option<Id> {
        let ui = self.ui()?;
        self.guilds.get(ui.global::<PrefsUi>().get_guild_index().max(0) as usize).map(|g| g.id)
    }

    pub fn pick_guild_avatar(&mut self) {
        let Some(gid) = self.picked_guild() else { return };
        self.prefs.guild_ids = vec![gid];
        self.upload_image("tu foto para este servidor", |s, id| {
            if let Some(gid) = s.prefs.guild_ids.first().copied() {
                s.send(ClientMsg::SetGuildAvatar { guild_id: gid, avatar: Some(id) });
                s.toast("¡Foto del servidor actualizada!".into());
            }
        });
    }

    pub fn clear_guild_avatar(&mut self) {
        let Some(gid) = self.picked_guild() else { return };
        self.send(ClientMsg::SetGuildAvatar { guild_id: gid, avatar: None });
    }

    // ---------- dispositivos ----------

    pub fn ask_sessions(&mut self) {
        self.send(ClientMsg::Sessions);
    }

    pub fn revoke_session(&mut self, id: String) {
        self.send(ClientMsg::SessionRevoke { id });
    }

    pub(super) fn on_sessions(&mut self, list: Vec<SessionInfo>) {
        let items: Vec<SessionItem> = list
            .iter()
            .map(|s| SessionItem {
                id: s.id.as_str().into(),
                device: s.device.as_str().into(),
                when: if s.current {
                    "Este dispositivo · conectado ahora".into()
                } else {
                    format!("Última conexión: {}", ago(s.last_seen)).into()
                },
                current: s.current,
            })
            .collect();
        self.prefs.m_sessions.set_vec(items);
    }

    // ---------- emojis de otros servidores ----------

    /// Un emoji de servidor por id: de mis servidores o de los que ya llegaron.
    /// Si no lo conozco, lo pido una sola vez (y se repinta cuando llega).
    pub(super) fn emoji_any(&self, id: Id) -> Option<&Emoji> {
        if let Some(e) = self.guilds.iter().flat_map(|g| g.emojis.iter()).find(|e| e.id == id) {
            return Some(e);
        }
        if let Some(e) = self.prefs.emojis.get(&id) {
            return Some(e);
        }
        if self.prefs.asked.borrow_mut().insert(id) {
            self.send(ClientMsg::EmojiLookup { ids: vec![id] });
        }
        None
    }

    /// Mis servidores, con el abierto primero.
    pub(super) fn guilds_current_first(&self) -> Vec<&Guild> {
        let cur = match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        };
        let mut v: Vec<&Guild> = self.guilds.iter().collect();
        v.sort_by_key(|g| Some(g.id) != cur);
        v
    }

    /// Al mandar: `:nombre:` de un emoji de OTRO servidor pasa a `<:nombre:id>`,
    /// así se ve en cualquier chat. Los del servidor abierto y los incluidos quedan igual.
    pub(super) fn tag_emojis(&self, text: &str) -> String {
        let here: Option<Id> = match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        };
        tag_emojis_with(text, |name| {
            if proto::emoji_index(name).is_some() || here.and_then(|g| self.guild(g)).is_some_and(|g| g.emojis.iter().any(|e| e.name == name)) {
                return None;
            }
            self.guilds.iter().flat_map(|g| g.emojis.iter()).find(|e| e.name == name).map(|e| e.id)
        })
    }

    pub(super) fn on_emoji_info(&mut self, emojis: Vec<Emoji>) {
        for e in emojis {
            self.prefs.emojis.insert(e.id, e);
        }
        self.refresh_messages(false);
    }
}

/// Cambia cada `:nombre:` por `<:nombre:id>` cuando `lookup` da un id (fuera de `código`).
fn tag_emojis_with(text: &str, lookup: impl Fn(&str) -> Option<Id>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut code = false;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('`') {
            code = !code;
        }
        if !code && rest.starts_with(':') && !out.ends_with('<') {
            if let Some(end) = rest[1..].find(':') {
                let name = &rest[1..1 + end];
                let ok = name.len() >= 2 && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if let Some(id) = ok.then(|| lookup(name)).flatten() {
                    out.push_str(&proto::emoji_tag(name, id));
                    i += end + 2;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn tags_only_other_server_emojis() {
        let lookup = |n: &str| (n == "pana").then_some(7);
        assert_eq!(super::tag_emojis_with("hola :pana: y :fire:", lookup), "hola <:pana:7> y :fire:");
        assert_eq!(super::tag_emojis_with("`:pana:` :pana:", lookup), "`:pana:` <:pana:7>");
        assert_eq!(super::tag_emojis_with("<:pana:7>", lookup), "<:pana:7>");
        assert_eq!(super::tag_emojis_with("10:30 y 11:45", lookup), "10:30 y 11:45");
    }
}
