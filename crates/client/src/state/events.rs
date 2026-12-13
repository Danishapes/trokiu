//! Lo que llega del servidor.

use super::*;

impl State {
    // ---------- red ----------

    pub fn on_event(&mut self, ev: Event) {
        let Some(ui) = self.ui() else { return };
        match ev {
            Event::Reconnecting => ui.global::<AppState>().set_online(false),
            Event::Failed(msg) => {
                ui.global::<AppState>().set_busy(false);
                ui.global::<AppState>().set_status(msg.into());
            }
            Event::Server(m) => self.on_server(m),
        }
    }

    pub(super) fn on_server(&mut self, m: ServerMsg) {
        let Some(ui) = self.ui() else { return };
        match m {
            ServerMsg::Ready { user, token, guilds, friends, dms, status, totp, blocked, unread } => {
                self.synced_reset();
                self.start_mute_clock();
                self.on_account(totp, blocked);
                ui.global::<AppState>().set_need_code(false);
                ui.global::<AppState>().set_login_code("".into());
                self.check_update();
                self.token = Some(token);
                self.save_config();
                self.remember(&user);
                self.me = Some(user);
                self.my_status = status;
                self.guilds = guilds;
                for f in &friends {
                    self.remember(&f.user);
                    self.presence.insert(f.user.id, f.status);
                    if let Some(a) = &f.activity {
                        self.v8.activities.insert(f.user.id, a.clone());
                    }
                }
                for d in &dms {
                    self.remember(&d.user);
                    for u in d.group.iter().flat_map(|g| g.members.iter()) {
                        self.remember(u);
                    }
                }
                self.friends = friends;
                self.dms = dms;
                // Lo que llegó mientras no estabas (guardado en el servidor)
                self.load_unread(unread);
                // Tras reconectar se piden de nuevo para no tener huecos.
                self.cache.clear();
                self.members.clear();
                self.typing.clear();
                self.voice_members.clear();
                self.speaking.clear();
                ui.global::<AppState>().set_logged_in(true);
                ui.global::<AppState>().set_resuming(false);
                ui.global::<AppState>().set_busy(false);
                ui.global::<AppState>().set_online(true);
                ui.global::<AppState>().set_status("".into());
                match self.view {
                    View::Guild(g) if self.guild(g).is_some() => self.open_guild(g),
                    _ => self.go_home(),
                }
                self.refresh_me();
                self.refresh_guilds();
                self.refresh_friends();
                self.refresh_badges();
                // Se cortó el internet estando en voz: volver a entrar solo
                if let Some(ch) = self.my_voice.take() {
                    let _ = self.voice_tx.send(VoiceCmd::Stop);
                    if self.channel_name(ch).is_some() {
                        self.join_voice(ch);
                    } else {
                        self.stop_voice_local();
                    }
                }
            }
            ServerMsg::GuildAdded(g) => {
                let id = g.id;
                match self.guilds.iter_mut().find(|x| x.id == id) {
                    Some(x) => *x = g,
                    None => self.guilds.push(g),
                }
                self.members.remove(&id);
                self.refresh_guilds();
                self.open_guild(id);
            }
            ServerMsg::GuildUpdated(g) => {
                let id = g.id;
                if let Some(x) = self.guilds.iter_mut().find(|x| x.id == id) {
                    *x = g;
                }
                self.refresh_guilds();
                if self.view == View::Guild(id) {
                    // El canal abierto se borró o ya no lo puedes ver: ir a otro
                    let gone = self.cur_channel.is_some_and(|c| self.channel_name(c).is_none());
                    if gone {
                        self.open_guild(id);
                    } else {
                        self.refresh_guild_header();
                        self.refresh_header();
                        self.refresh_sidebar();
                        self.refresh_members();
                        self.refresh_messages(false);
                    }
                }
                self.after_guild_update(id);
                self.refresh_sounds();
            }
            ServerMsg::MemberUpdated { guild_id, member } => {
                self.on_member_updated(guild_id, member);
                self.render_guild_avatar();
            }
            ServerMsg::Bans { guild_id, bans } => self.on_bans(guild_id, bans),
            ServerMsg::Inbox { messages } => self.on_inbox(messages),
            ServerMsg::SoundPlayed { sound_id, file, .. } => self.on_sound_played(sound_id, file),
            ServerMsg::MyPrivacy(p) => self.on_my_privacy(p),
            ServerMsg::MyProfile(p) => self.on_my_profile(p),
            ServerMsg::EmojiInfo { emojis } => self.on_emoji_info(emojis),
            ServerMsg::Sessions { list } => self.on_sessions(list),
            ServerMsg::Activity { user_id, text } => self.on_activity(user_id, text),
            ServerMsg::DmRemoved { channel_id } => self.on_dm_removed(channel_id),
            ServerMsg::TotpSecret { secret, uri } => self.on_totp_secret(secret, uri),
            ServerMsg::Account { totp, blocked } => self.on_account(totp, blocked),
            ServerMsg::Info { message } => self.toast(message),
            ServerMsg::ReadAck { channel_id } => self.read_elsewhere(channel_id),
            ServerMsg::ThreadOpened { channel_id, thread } => self.show_thread(channel_id, thread),
            ServerMsg::VoiceMoved { channel_id } => {
                if self.my_voice.is_some() {
                    self.join_voice(channel_id);
                    let name = self.channel_name(channel_id).map(|c| c.0).unwrap_or_default();
                    self.toast(format!("Un moderador te movió a {name}"));
                }
            }
            ServerMsg::GuildRemoved { guild_id, reason } => {
                let in_it = self.my_voice.is_some_and(|v| self.guild(guild_id).is_some_and(|g| g.channels.iter().any(|c| c.id == v)));
                self.guilds.retain(|g| g.id != guild_id);
                if in_it {
                    self.stop_voice_local();
                }
                self.refresh_guilds();
                if self.view == View::Guild(guild_id) {
                    self.go_home();
                }
                self.toast(reason);
            }
            ServerMsg::ChannelCreated(c) => {
                let gid = c.guild_id;
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == gid) {
                    if !g.channels.iter().any(|x| x.id == c.id) {
                        g.channels.push(c);
                    }
                }
                if self.view == View::Guild(gid) {
                    self.refresh_sidebar();
                }
            }
            ServerMsg::ChannelDeleted { guild_id, channel_id } => {
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == guild_id) {
                    g.channels.retain(|c| c.id != channel_id);
                }
                self.cache.remove(&channel_id);
                self.unread.remove(&channel_id);
                if self.view == View::Guild(guild_id) {
                    if self.cur_channel == Some(channel_id) {
                        self.open_guild(guild_id);
                    } else {
                        self.refresh_sidebar();
                    }
                }
                self.refresh_guilds();
            }
            ServerMsg::MemberJoined { guild_id, user } => {
                self.remember(&user);
                self.presence.insert(user.id, Status::Online);
                if let Some(list) = self.members.get_mut(&guild_id) {
                    if !list.iter().any(|m| m.user.id == user.id) {
                        list.push(Member {
                            user: user.clone(),
                            online: true,
                            status: Status::Online,
                            roles: Vec::new(),
                            nick: None,
                            timeout_until: 0,
                            server_mute: false,
                            server_deaf: false,
                            avatar: None,
                            activity: None,
                        });
                    }
                }
                if self.view == View::Guild(guild_id) {
                    self.refresh_members();
                }
                if let Some(g) = self.guild(guild_id) {
                    let text = format!("{} se unió a {}", user.username, g.name);
                    self.toast(text);
                }
            }
            ServerMsg::MemberLeft { guild_id, user_id } => {
                if let Some(list) = self.members.get_mut(&guild_id) {
                    list.retain(|m| m.user.id != user_id);
                }
                if self.view == View::Guild(guild_id) {
                    self.refresh_members();
                }
            }
            ServerMsg::Members { guild_id, members } => {
                for m in &members {
                    if let Some(a) = &m.activity {
                        self.v8.activities.insert(m.user.id, a.clone());
                    }
                    self.remember(&m.user);
                    self.presence.insert(m.user.id, if m.online { m.status } else { Status::Offline });
                }
                self.members.insert(guild_id, members);
                if self.view == View::Guild(guild_id) {
                    self.refresh_members();
                }
                self.refresh_gs_members();
                self.refresh_gs_roles();
                if self.view == View::Guild(guild_id) {
                    self.refresh_messages(false);
                    self.refresh_side_items();
                    self.refresh_header();
                }
                self.render_guild_avatar();
            }
            ServerMsg::Presence { user_id, online, status } => {
                let st = if online { if status == Status::Offline { Status::Online } else { status } } else { Status::Offline };
                if Some(user_id) == self.me_id() {
                    if online {
                        self.my_status = st;
                    }
                    self.refresh_me();
                } else {
                    self.presence.insert(user_id, st);
                    for f in self.friends.iter_mut().filter(|f| f.user.id == user_id) {
                        f.status = st;
                    }
                }
                self.refresh_people();
            }
            ServerMsg::UserUpdated(u) => {
                self.users.insert(u.id, u.clone());
                if Some(u.id) == self.me_id() {
                    self.me = Some(u);
                    self.refresh_me();
                }
                self.refresh_people();
                self.refresh_messages(false);
            }
            ServerMsg::FriendUpdate(f) => {
                self.remember(&f.user);
                self.presence.insert(f.user.id, f.status);
                if let Some(a) = &f.activity {
                    self.v8.activities.insert(f.user.id, a.clone());
                }
                let incoming = f.state == FriendState::Incoming;
                let accepted = f.state == FriendState::Friend;
                let name = f.user.username.clone();
                let was_outgoing =
                    self.friends.iter().any(|x| x.user.id == f.user.id && x.state == FriendState::Outgoing);
                match self.friends.iter_mut().find(|x| x.user.id == f.user.id) {
                    Some(x) => *x = f,
                    None => self.friends.push(f),
                }
                self.refresh_friends();
                self.refresh_badges();
                if incoming {
                    self.toast(format!("{name} te mandó una solicitud de amistad"));
                    if self.my_status != Status::Dnd && !self.cfg.no_sounds {
                        notify::ding();
                    }
                    if let Some(ui) = self.ui() {
                        notify::flash(&ui);
                    }
                } else if accepted && was_outgoing {
                    self.toast(format!("{name} aceptó tu solicitud"));
                } else if !accepted {
                    self.toast(format!("Solicitud enviada a {name}"));
                    if let Some(ui) = self.ui() {
                        ui.global::<AppState>().set_dialog_text("".into());
                    }
                }
            }
            ServerMsg::FriendRemoved { user_id } => {
                self.friends.retain(|f| f.user.id != user_id);
                self.refresh_friends();
                self.refresh_badges();
            }
            ServerMsg::DmOpened(dm) => {
                if self.on_group_opened(dm.clone()) {
                    return;
                }
                self.remember(&dm.user);
                let ch = dm.channel_id;
                let uid = dm.user.id;
                if !self.dms.iter().any(|d| d.channel_id == ch) {
                    self.dms.insert(0, dm);
                }
                self.open_dm(Some(ch));
                if self.call_after_open.take() == Some(uid) {
                    self.join_voice(ch);
                }
            }
            ServerMsg::History { channel_id, before, messages } => {
                for m in &messages {
                    self.remember(&m.author);
                }
                self.note_threads(&messages);
                let full = messages.len() as u32 >= HISTORY_PAGE;
                let c = self.cache.entry(channel_id).or_insert_with(|| ChanCache {
                    msgs: VecDeque::new(),
                    has_more: false,
                    loading: false,
                });
                c.loading = false;
                c.has_more = full;
                if before.is_none() {
                    c.msgs = messages.into();
                } else {
                    for m in messages.into_iter().rev() {
                        c.msgs.push_front(m);
                    }
                }
                if let Some(n) = self.pending_marker.remove(&channel_id) {
                    self.mark_new(channel_id, n);
                }
                if self.msgs7.thread_open == Some(channel_id) {
                    self.refresh_thread_panel();
                }
                if self.chat_channel() == Some(channel_id) {
                    self.refresh_messages(before.is_none());
                }
                self.goto_try();
            }
            ServerMsg::Message(m) => self.on_message(m),
            ServerMsg::MessageUpdated(m) => {
                let ch = m.channel_id;
                self.note_threads(std::slice::from_ref(&m));
                if let Some(c) = self.cache.get_mut(&ch) {
                    if let Some(x) = c.msgs.iter_mut().find(|x| x.id == m.id) {
                        *x = m;
                    }
                }
                if self.chat_channel() == Some(ch) {
                    self.refresh_messages(false);
                }
                if self.msgs7.thread_open == Some(ch) {
                    self.refresh_thread_panel();
                }
            }
            ServerMsg::MessageDeleted { channel_id, message_id } => {
                if let Some(c) = self.cache.get_mut(&channel_id) {
                    c.msgs.retain(|m| m.id != message_id);
                }
                if self.chat_channel() == Some(channel_id) {
                    self.refresh_messages(false);
                }
            }
            ServerMsg::Typing { channel_id, user } => {
                let list = self.typing.entry(channel_id).or_default();
                list.retain(|(n, _)| *n != user.username);
                list.push((user.username, Instant::now()));
                self.refresh_typing();
                self.start_typing_timer();
            }
            ServerMsg::VoiceReady { channel_id, session, key, udp_port } => {
                if self.my_voice != Some(channel_id) {
                    return;
                }
                let (Some(key), Some(me)) = (parse_key_hex(&key), self.me_id()) else { return };
                let _ = self.voice_tx.send(VoiceCmd::Start { host: host_of(&self.server), port: udp_port, session, key, me: me as u32 });
                let _ = self.video_tx.send(VideoCmd::Joined { me: me as u32 });
                self.watch_opt_in();
                if self.muted || self.deafened {
                    self.send(ClientMsg::VoiceSet { muted: self.muted, deafened: self.deafened });
                }
            }
            ServerMsg::VoiceMembers { channel_id, members } => {
                for m in &members {
                    self.remember(&m.user);
                }
                // Quien apagó su cámara/pantalla: soltar su última imagen
                let live: HashSet<(u32, u8)> = members
                    .iter()
                    .flat_map(|m| {
                        let id = m.user.id as u32;
                        [(m.camera, (id, 0u8)), (m.screen, (id, 1u8))].into_iter().filter(|x| x.0).map(|x| x.1)
                    })
                    .collect();
                if self.my_voice == Some(channel_id) {
                    let me = self.me_id().unwrap_or(0) as u32;
                    self.frames.retain(|k, _| k.0 == me || live.contains(k));
                }
                if members.is_empty() {
                    self.voice_members.remove(&channel_id);
                } else {
                    self.voice_members.insert(channel_id, members);
                }
                self.voice_cues(channel_id);
                self.call_members_changed(channel_id);
                self.refresh_guilds();
                // Si te estaban llamando y la otra persona colgó, deja de sonar
                if let Some((ch, _)) = &self.ringing {
                    if *ch == channel_id && !self.voice_members.contains_key(&channel_id) {
                        self.stop_ringing();
                    }
                }
                self.refresh_voice();
                self.refresh_tiles();
            }
            ServerMsg::VoiceEnded { reason } => {
                self.stop_voice_local();
                self.toast(reason);
            }
            ServerMsg::CallRing { channel_id, from } => {
                if self.my_voice == Some(channel_id) {
                    return;
                }
                self.remember(&from);
                if !self.dms.iter().any(|d| d.channel_id == channel_id) {
                    self.dms.insert(0, Dm { channel_id, user: from.clone(), last_message: 0, group: None });
                    self.refresh_dms();
                }
                self.start_ringing(channel_id, from);
            }
            ServerMsg::CallDeclined { channel_id, by } => {
                self.toast(format!("{} no puede contestar ahora", by.username));
                // En un privado, si el otro no puede, se cuelga; en un grupo pueden contestar los demás
                let alone = self.voice_members.get(&channel_id).is_none_or(|m| m.len() <= 1);
                let group = self.dms.iter().any(|d| d.channel_id == channel_id && d.group.is_some());
                if self.my_voice == Some(channel_id) && alone && !group {
                    self.stop_calling();
                    self.leave_voice();
                }
            }
            ServerMsg::VideoKeyframeRequest => {
                let _ = self.video_tx.send(VideoCmd::Keyframe);
            }
            ServerMsg::Error { code, message } => {
                if code == "bad_token" {
                    self.token = None;
                    self.save_config();
                    self.reset(&message);
                } else if self.me.is_none() {
                    ui.global::<AppState>().set_busy(false);
                    if code == "totp_required" || code == "totp_bad" {
                        ui.global::<AppState>().set_need_code(true);
                    }
                    ui.global::<AppState>().set_status(message.into());
                } else {
                    self.toast(message);
                }
            }
            ServerMsg::Pins { channel_id, messages } => {
                if self.pins_of == Some(channel_id) {
                    let items = self.mini_items(&messages);
                    self.m_pins.set_vec(items);
                }
            }
            ServerMsg::SearchResults { query, messages, total, offset } => self.on_search_results(&query, &messages, total, offset),
            ServerMsg::Synced { data } => self.on_synced(data),
            ServerMsg::ChannelUpdated(c) => {
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == c.guild_id) {
                    if let Some(x) = g.channels.iter_mut().find(|x| x.id == c.id) {
                        *x = c;
                    }
                }
                self.refresh_sidebar();
                self.refresh_header();
            }
            ServerMsg::Profile { user, created_at, mutual_guilds, friend, extra } => {
                // Pedido en silencio para el panel de la derecha de un privado
                if self.dm_panel_take(user.id, created_at, &mutual_guilds, &extra) {
                    self.remember(&user);
                    self.want_anim(user.id);
                    return;
                }
                self.on_profile_extra(user.id, extra);
                self.remember(&user);
                let me = self.me_id() == Some(user.id);
                ui.global::<AppState>().set_profile(self.person(&user, self.user_status(user.id), 0, 0, 0));
                let days = ((chrono::Utc::now().timestamp_millis() - created_at).max(0) / 86_400_000) as i32;
                ui.global::<crate::Prefs>().set_card_days(days);
                ui.global::<AppState>().set_profile_since(
                    Local.timestamp_millis_opt(created_at).single().map(|t| fmt_date(t.date_naive())).unwrap_or_default().into(),
                );
                ui.global::<AppState>().set_profile_mutual(mutual_guilds.join(" · ").into());
                ui.global::<AppState>().set_profile_friend(match friend {
                    Some(FriendState::Friend) => 0,
                    Some(FriendState::Incoming) => 1,
                    Some(FriendState::Outgoing) => 2,
                    None => -1,
                });
                ui.global::<AppState>().set_profile_is_me(me);
                ui.global::<AppState>().set_profile_open(true);
                self.want_anim(user.id);
            }
            ServerMsg::Pong => {}
        }
    }
}
