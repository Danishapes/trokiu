//! Acciones sobre mensajes y canales, volumen y pantalla completa.

use super::*;

impl State {
    // ---------- mensajes: copiar, fijar, enlaces, perfiles ----------

    pub fn copy_message(&mut self, id: Id) {
        let Some(text) = self.find_msg(id).map(|m| m.content.clone()) else { return };
        if copy_to_clipboard(&text) {
            self.toast("Mensaje copiado".into());
        }
    }

    pub fn pin_message(&mut self, id: Id) {
        let on = !self.find_msg(id).is_some_and(|m| m.pinned);
        self.send(ClientMsg::Pin { message_id: id, on });
        self.toast(if on { "Mensaje fijado".into() } else { "Mensaje quitado de fijados".into() });
        if let (Some(ui), Some(ch)) = (self.ui(), self.chat_channel()) {
            if ui.global::<AppState>().get_side_panel() == 1 {
                self.send(ClientMsg::Pins { channel_id: ch });
            }
        }
    }

    pub fn open_link(&mut self, url: &str) {
        winsys::open_url(url);
    }

    pub fn message_profile(&mut self, id: Id) {
        if let Some(uid) = self.find_msg(id).map(|m| m.author.id) {
            self.show_profile(uid);
        }
    }

    pub fn show_profile(&mut self, user_id: Id) {
        self.send(ClientMsg::Profile { user_id });
    }

    pub fn open_pins(&mut self) {
        let (Some(ui), Some(ch)) = (self.ui(), self.chat_channel()) else { return };
        if ui.global::<AppState>().get_side_panel() == 1 {
            ui.global::<AppState>().set_side_panel(0);
            return;
        }
        self.pins_of = Some(ch);
        self.m_pins.set_vec(Vec::new());
        ui.global::<AppState>().set_side_panel(1);
        self.send(ClientMsg::Pins { channel_id: ch });
    }

    pub fn run_search(&mut self, query: &str) {
        let Some(ui) = self.ui() else { return };
        if query.trim().chars().count() < 2 {
            return self.toast("Escribe al menos 2 letras para buscar".into());
        }
        let (guild_id, channel_id) = match self.view {
            View::Guild(g) => (Some(g), None),
            View::Home => (None, self.current_dm),
        };
        if guild_id.is_none() && channel_id.is_none() {
            return;
        }
        ui.global::<AppState>().set_side_panel(2);
        ui.global::<AppState>().set_searching(true);
        self.m_search.set_vec(Vec::new());
        self.send(ClientMsg::Search { guild_id, channel_id, query: query.trim().into() });
    }

    pub fn jump_to(&mut self, message_id: Id) {
        if let Some(ch) = self.jump_index.get(&message_id).copied() {
            if self.chat_channel() != Some(ch) {
                let panel = self.ui().map(|u| u.global::<AppState>().get_side_panel()).unwrap_or(0);
                self.open_any(ch);
                // que el panel de resultados siga abierto
                if let Some(ui) = self.ui() {
                    ui.global::<AppState>().set_side_panel(panel);
                }
            }
            self.goto_in(ch, message_id);
        }
    }

    // ---------- canales: leído, silencio, nombre, avisos ----------

    pub fn channel_mark_read(&mut self, channel: Id) {
        self.read_now(channel);
        self.read_marker.remove(&channel);
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_badges();
    }

    pub fn channel_toggle_mute(&mut self, channel: Id) {
        let muted = if let Some(i) = self.cfg.muted_channels.iter().position(|c| *c == channel) {
            self.cfg.muted_channels.remove(i);
            false
        } else {
            self.cfg.muted_channels.push(channel);
            true
        };
        self.save_config();
        self.toast(if muted { "Silenciado: no te avisará".into() } else { "Te volverá a avisar".into() });
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_header();
        self.refresh_badges();
    }

    pub fn rename_channel(&mut self, channel_id: Id, name: &str) {
        self.send(ClientMsg::ChannelRename { channel_id, name: name.into() });
    }

    pub fn set_guild_notify(&mut self, level: i32) {
        let View::Guild(g) = self.view else { return };
        self.cfg.guild_notify.insert(g, level.clamp(0, 2) as u8);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_guild_notify(level);
        }
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_badges();
    }

    pub fn change_guild_icon(&mut self) {
        let View::Guild(guild_id) = self.view else { return };
        let Some(token) = self.token.clone() else { return };
        let Some(path) = pick_file(true) else { return };
        let base = self.http.base();
        self.toast("Subiendo el ícono…".into());
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) if att.kind == AttachKind::Image => s.send(ClientMsg::GuildIcon { guild_id, icon: Some(att.id) }),
                    Ok(_) => s.toast("Eso no es una imagen".into()),
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    // ---------- volumen, pantalla completa y qué compartir ----------

    pub fn open_volume(&mut self, user_id: Id) {
        if Some(user_id) == self.me_id() {
            return;
        }
        let Some(ui) = self.ui() else { return };
        let name = self.users.get(&user_id).map(|u| u.username.clone()).unwrap_or_default();
        let vol = self.cfg.volumes.get(&user_id).copied().unwrap_or(1.0);
        ui.global::<AppState>().set_vol_user(user_id as i32);
        ui.global::<AppState>().set_vol_name(name.into());
        ui.global::<AppState>().set_vol_value(vol * 100.0);
        ui.global::<AppState>().set_vol_open(true);
    }

    pub fn set_user_volume(&mut self, user_id: Id, value: f32) {
        let gain = (value / 100.0).clamp(0.0, 2.0);
        let _ = self.voice_tx.send(VoiceCmd::SetVolume { user: user_id as u32, gain });
        if (gain - 1.0).abs() < 0.01 {
            self.cfg.volumes.remove(&user_id);
        } else {
            self.cfg.volumes.insert(user_id, gain);
        }
        self.save_config();
    }

    pub fn toggle_fullscreen(&mut self) {
        let Some(ui) = self.ui() else { return };
        self.fullscreen = !self.fullscreen;
        if self.fullscreen && ui.global::<AppState>().get_focus_tile() < 0 {
            ui.global::<AppState>().set_focus_tile(0);
        }
        ui.window().set_fullscreen(self.fullscreen);
        ui.global::<AppState>().set_fullscreen(self.fullscreen);
    }

    pub fn pick_source(&mut self, index: i32) {
        let Some(ui) = self.ui() else { return };
        let Some(mut pick) = self.screen_picks.get(index as usize).copied() else { return };
        pick.quality = self.cfg.stream_quality.unwrap_or(1).min(4);
        self.screen = true;
        let _ = self.video_tx.send(VideoCmd::Screen(Some(pick)));
        self.screen_audio(ui.global::<AppState>().get_share_audio());
        self.after_video_toggle();
        self.m_sources.set_vec(Vec::new());
    }
}
