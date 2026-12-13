//! Cómo se ve un servidor o un grupo (v0.9.14): ícono, banner (la imagen grande
//! arriba de la lista de canales), descripción y la foto de los grupos.

use super::*;

/// Qué imagen del servidor: 0 ícono · 1 banner.
const BANNER: i32 = 1;

impl State {
    /// Elegir y subir el ícono (0) o el banner (1) del servidor abierto.
    pub fn change_guild_image(&mut self, which: i32) {
        let View::Guild(guild_id) = self.view else { return };
        self.pick_and_upload_image(if which == BANNER { "Subiendo el banner…" } else { "Subiendo el ícono…" }, move |s, id| {
            s.send(if which == BANNER {
                ClientMsg::GuildBanner { guild_id, banner: Some(id) }
            } else {
                ClientMsg::GuildIcon { guild_id, icon: Some(id) }
            });
        });
    }

    pub fn remove_guild_image(&mut self, which: i32) {
        let View::Guild(guild_id) = self.view else { return };
        self.send(match which {
            BANNER => ClientMsg::GuildBanner { guild_id, banner: None },
            _ => ClientMsg::GuildIcon { guild_id, icon: None },
        });
    }

    /// Guardar nombre y descripción desde Ajustes del servidor → Vista general.
    pub fn save_guild_overview(&mut self, name: &str, description: &str) {
        let View::Guild(guild_id) = self.view else { return };
        let Some(g) = self.guild(guild_id) else { return };
        let (old_name, old_desc) = (g.name.clone(), g.description.clone());
        let name = name.trim();
        if !name.is_empty() && name != old_name {
            self.send(ClientMsg::GuildRename { guild_id, name: name.to_owned() });
        }
        if description.trim() != old_desc {
            self.send(ClientMsg::GuildDescription { guild_id, description: description.trim().to_owned() });
        }
        self.toast("Cambios guardados".into());
    }

    /// Foto del grupo abierto.
    pub fn change_group_icon(&mut self) {
        let Some(channel_id) = self.current_group() else { return };
        self.pick_and_upload_image("Subiendo la foto del grupo…", move |s, id| {
            s.send(ClientMsg::GroupIcon { channel_id, icon: Some(id) });
        });
    }

    pub fn remove_group_icon(&mut self) {
        if let Some(channel_id) = self.current_group() {
            self.send(ClientMsg::GroupIcon { channel_id, icon: None });
        }
    }

    fn current_group(&self) -> Option<Id> {
        let c = self.current_dm?;
        self.dms.iter().find(|d| d.channel_id == c && d.group.is_some()).map(|d| d.channel_id)
    }

    /// Elige una imagen, la sube y entrega su id (en el hilo de la interfaz).
    fn pick_and_upload_image(&mut self, label: &str, done: impl FnOnce(&mut State, String) + Send + 'static) {
        let Some(token) = self.token.clone() else { return };
        let Some(path) = pick_file(true) else { return };
        let base = self.http.base();
        self.toast(label.into());
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) if att.kind == AttachKind::Image => done(s, att.id),
                    Ok(_) => s.toast("Eso no es una imagen".into()),
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    /// Ícono, banner y descripción del servidor abierto, para la barra y los ajustes.
    pub(super) fn apply_guild_look(&self, ui: &AppWindow, g: &Guild) {
        let st = ui.global::<AppState>();
        let icon = g.icon.as_deref().and_then(|i| self.image(i, "", Kind::Avatar));
        st.set_has_guild_icon(icon.is_some());
        st.set_guild_icon(icon.unwrap_or_default());
        let banner = g.banner.as_deref().and_then(|b| self.image(b, "", Kind::Thumb));
        st.set_has_guild_banner(banner.is_some());
        st.set_guild_banner(banner.unwrap_or_default());
        st.set_guild_desc(g.description.as_str().into());
    }
}
