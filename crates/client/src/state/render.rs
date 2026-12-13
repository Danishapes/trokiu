//! Pintar la interfaz: barra, servidores, encabezados y personas.

use super::*;

impl State {
    // ---------- pintar ----------

    pub(super) fn refresh_me(&self) {
        let (Some(ui), Some(me)) = (self.ui(), self.me.as_ref()) else { return };
        let (img, has) = self.avatar_of(me.id);
        ui.global::<AppState>().set_me_name(me.username.as_str().into());
        ui.global::<AppState>().set_me_initial(initial(&me.username).into());
        ui.global::<AppState>().set_me_color(color_for(&me.username));
        ui.global::<AppState>().set_me_avatar(img);
        ui.global::<AppState>().set_me_has_avatar(has);
        ui.global::<AppState>().set_me_status(status_int(self.my_status));
        ui.global::<AppState>().set_me_status_text(me.status_text.as_str().into());
        self.want_anim(me.id);
    }

    /// Número que se muestra para un canal según cómo quieras que te avise.
    pub(super) fn badge_for(&self, channel: Id) -> i32 {
        let u = self.unread.get(&channel).copied().unwrap_or_default();
        match self.notify_level(channel) {
            0 => u.count,
            1 => u.mentions,
            _ => 0,
        }
    }

    pub(super) fn refresh_guilds(&self) {
        self.render_guild_avatar();
        let items: Vec<GuildItem> = self
            .guilds
            .iter()
            .map(|g| {
                let (unread, count) = g.channels.iter().fold((false, 0), |(u, n), c| {
                    let x = self.unread.get(&c.id).copied().unwrap_or_default();
                    (u || (x.count > 0 && self.notify_level(c.id) < 2), n + self.badge_for(c.id))
                });
                // Ícono arriba a la derecha: altavoz si hay gente en voz, pantalla si alguien transmite
                let activity = g
                    .channels
                    .iter()
                    .filter_map(|c| self.voice_members.get(&c.id))
                    .map(|l| if l.iter().any(|m| m.screen) { 2 } else if l.is_empty() { 0 } else { 1 })
                    .max()
                    .unwrap_or(0);
                let (icon, has_icon) = match g.icon.as_deref().and_then(|i| self.image(i, "", Kind::Avatar)) {
                    Some(img) => (img, true),
                    None => (Image::default(), false),
                };
                GuildItem {
                    id: g.id as i32,
                    name: g.name.as_str().into(),
                    initial: initial(&g.name).into(),
                    color: color_for(&g.name),
                    unread,
                    mentions: count,
                    icon,
                    has_icon,
                    activity,
                }
            })
            .collect();
        self.m_guilds.set_vec(items);
    }

    pub(super) fn refresh_badges(&mut self) {
        let Some(ui) = self.ui() else { return };
        let not_in_rail = self.refresh_rail_dms();
        let pending = self.friends.iter().filter(|f| f.state == FriendState::Incoming).count() as i32;
        let dm_unread: i32 = self.dms.iter().map(|d| self.badge_for(d.channel_id)).sum();
        ui.global::<AppState>().set_pending_count(pending);
        ui.global::<AppState>().set_home_badge(pending + not_in_rail);
        // Total: título de la ventana y número rojo en la barra de tareas
        let guilds: i32 = self.guilds.iter().flat_map(|g| &g.channels).map(|c| self.badge_for(c.id)).sum();
        let total = (pending + dm_unread + guilds).max(0) as u32;
        ui.global::<AppState>().set_window_title(if total > 0 { format!("({total}) Trokiu") } else { "Trokiu".into() }.into());
        if self.hwnd.is_none() {
            self.hwnd = hwnd_of(&ui);
        }
        if let Some(h) = self.hwnd {
            winsys::set_badge(h, if self.cfg.no_badge { 0 } else { total });
        }
    }

    pub(super) fn refresh_guild_header(&self) {
        let (Some(ui), View::Guild(id)) = (self.ui(), self.view) else { return };
        let Some(g) = self.guild(id) else { return };
        ui.global::<AppState>().set_guild_name(g.name.as_str().into());
        // Modo streamer: el código no se ve (sí se puede copiar)
        ui.global::<AppState>().set_invite(if self.streamer_hide() { "••••••••".into() } else { g.invite.as_str().into() });
        ui.global::<AppState>().set_is_owner(self.me_id() == Some(g.owner_id));
        self.apply_guild_look(&ui, g);
        self.apply_guild_perms(&ui, g);
        ui.global::<AppState>().set_guild_notify(self.cfg.guild_notify.get(&id).copied().unwrap_or(0) as i32);
    }

    pub(super) fn refresh_header(&self) {
        let Some(ui) = self.ui() else { return };
        self.refresh_call_panel();
        self.apply_channel_perms(&ui);
        match self.view {
            View::Home => match self.current_dm.and_then(|c| self.dms.iter().find(|d| d.channel_id == c)) {
                Some(d) if d.group.is_some() => {
                    let g = d.group.as_ref().unwrap();
                    ui.global::<AppState>().set_chat_kind(2);
                    ui.global::<AppState>().set_chat_title(self.group_title(g).into());
                    ui.global::<AppState>().set_dm_peer(self.group_person(d, g));
                    ui.global::<AppState>().set_dm_muted(self.cfg.muted_channels.contains(&d.channel_id));
                    self.refresh_group_panel(Some(g));
                }
                Some(d) => {
                    self.refresh_group_panel(None);
                    ui.global::<AppState>().set_chat_kind(2);
                    ui.global::<AppState>().set_chat_title(d.user.username.as_str().into());
                    ui.global::<AppState>().set_dm_peer(self.person(&d.user, self.user_status(d.user.id), 0, d.channel_id, 0));
                    ui.global::<AppState>().set_dm_muted(self.cfg.muted_channels.contains(&d.channel_id));
                }
                None => ui.global::<AppState>().set_chat_kind(0),
            },
            View::Guild(_) => match self.cur_channel.and_then(|c| self.channel_name(c)) {
                Some((name, _, _)) => {
                    ui.global::<AppState>().set_chat_kind(1);
                    ui.global::<AppState>().set_chat_title(name.into());
                }
                None => ui.global::<AppState>().set_chat_kind(0),
            },
        }
    }

    pub(super) fn refresh_sidebar(&self) {
        match self.view {
            View::Home => self.refresh_dms(),
            View::Guild(_) => self.refresh_side_items(),
        }
    }

    pub(super) fn refresh_dms(&self) {
        let items: Vec<PersonItem> = self
            .dms
            .iter()
            .filter(|d| self.dm_visible(d))
            .map(|d| match &d.group {
                Some(g) => self.group_person(d, g),
                None => self.person(&d.user, self.user_status(d.user.id), 0, d.channel_id, self.badge_for(d.channel_id)),
            })
            .collect();
        self.m_dms.set_vec(items);
    }

    pub(super) fn refresh_friends(&self) {
        let tag = |s: FriendState| match s {
            FriendState::Friend => 0,
            FriendState::Incoming => 1,
            FriendState::Outgoing => 2,
        };
        let mut sorted: Vec<&Friend> = self.friends.iter().collect();
        sorted.sort_by(|a, b| a.user.username.to_lowercase().cmp(&b.user.username.to_lowercase()));
        let item = |f: &Friend| {
            let st = if f.state == FriendState::Friend { self.user_status(f.user.id) } else { Status::Offline };
            let mut p = self.person(&f.user, st, tag(f.state), 0, 0);
            if f.state != FriendState::Friend {
                p.status = -1;
                p.status_text =
                    if f.state == FriendState::Incoming { "Te mandó una solicitud" } else { "Solicitud enviada" }.into();
            }
            p
        };
        let friends: Vec<&&Friend> = sorted.iter().filter(|f| f.state == FriendState::Friend).collect();
        self.m_f_online
            .set_vec(friends.iter().filter(|f| self.user_status(f.user.id) != Status::Offline).map(|f| item(f)).collect::<Vec<_>>());
        self.m_f_all.set_vec(friends.iter().map(|f| item(f)).collect::<Vec<_>>());
        self.m_f_pending
            .set_vec(sorted.iter().filter(|f| f.state != FriendState::Friend).map(|f| item(f)).collect::<Vec<_>>());
        self.refresh_active_now();
    }

    pub(super) fn refresh_members(&self) {
        self.refresh_member_groups();
    }

    /// Todo lo que muestra personas (cambió una foto o un estado).
    pub(super) fn refresh_people(&self) {
        self.refresh_dms();
        self.refresh_friends();
        self.refresh_members();
        self.refresh_voice();
        self.refresh_header();
        self.refresh_tiles();
    }
}

impl State {
    pub(super) fn voice_user(&self, m: &VoiceMember) -> VoiceUserItem {
        let name = self.users.get(&m.user.id).map(|u| u.username.as_str()).unwrap_or(&m.user.username);
        let (avatar, has_avatar) = self.avatar_of(m.user.id);
        VoiceUserItem {
            id: m.user.id as i32,
            name: name.into(),
            initial: initial(name).into(),
            color: color_for(name),
            avatar,
            has_avatar,
            speaking: self.speaking.contains(&m.user.id),
            muted: m.muted,
            deafened: m.deafened,
            camera: m.camera,
            screen: m.screen,
            server_mute: m.server_mute,
            server_deaf: m.server_deaf,
        }
    }

    pub(super) fn refresh_voice(&self) {
        self.refresh_side_items();
        self.refresh_active_now();
    }

    /// Mosaico de la sala de voz: una tarjeta por persona y otra por cada pantalla compartida.
    /// Cambia solo la imagen de un cuadro que ya muestra video. false = hay que
    /// rehacer el mosaico (cuadro nuevo, o todavía sin imagen).
    pub(super) fn set_tile_frame(&self, user: u32, stream: u8, img: Image) -> bool {
        use slint::Model;
        for i in 0..self.m_tiles.row_count() {
            let Some(mut t) = self.m_tiles.row_data(i) else { continue };
            if t.user_id as u32 != user || t.screen != (stream == 1) {
                continue;
            }
            if !t.has_frame {
                return false;
            }
            t.frame = img;
            self.m_tiles.set_row_data(i, t);
            return true;
        }
        false
    }

    pub(super) fn refresh_tiles(&self) {
        let Some(ui) = self.ui() else { return };
        let Some(ch) = self.my_voice else {
            self.m_tiles.set_vec(Vec::new());
            return;
        };
        let mut tiles = Vec::new();
        for m in self.voice_members.get(&ch).map(|l| l.as_slice()).unwrap_or(&[]) {
            let u = self.voice_user(m);
            let id = m.user.id as u32;
            for (stream, on) in [(0u8, true), (1u8, m.screen)] {
                if !on {
                    continue;
                }
                let frame = if stream == 0 && !m.camera { None } else { self.frames.get(&(id, stream)).cloned() };
                tiles.push(Tile {
                    user_id: u.id,
                    name: if stream == 1 { format!("{} · pantalla", u.name).into() } else { u.name.clone() },
                    initial: u.initial.clone(),
                    color: u.color,
                    avatar: u.avatar.clone(),
                    has_avatar: u.has_avatar,
                    speaking: u.speaking && stream == 0,
                    muted: u.muted,
                    has_frame: frame.is_some(),
                    frame: frame.unwrap_or_default(),
                    screen: stream == 1,
                    mine: Some(m.user.id) == self.me_id(),
                    live: stream == 1 && self.is_live_unwatched(m.user.id),
                });
            }
        }
        let n = tiles.len().max(1);
        let cols = match n {
            1 => 1,
            2 => 2,
            3 | 4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        ui.global::<AppState>().set_tile_cols(cols);
        self.m_tiles.set_vec(tiles);
    }

    pub(super) fn scroll_bottom(&self) {
        let ui = self.ui.clone();
        Timer::single_shot(Duration::from_millis(30), move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_scroll_to_bottom();
            }
        });
    }

    pub fn toast(&self, text: String) {
        let Some(ui) = self.ui() else { return };
        ui.global::<AppState>().set_toast(text.into());
        let weak = self.ui.clone();
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_millis(3500), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<AppState>().set_toast("".into());
            }
        });
    }

    /// La ventana recuperó el foco: lo que estás viendo ya está leído.
    pub fn on_focus(&mut self) {
        if let Some(c) = self.chat_channel() {
            if self.unread.contains_key(&c) {
                self.read_now(c);
                self.refresh_guilds();
                self.refresh_sidebar();
                self.refresh_badges();
            }
        }
    }
}
