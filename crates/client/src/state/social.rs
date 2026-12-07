//! Amigos, privados, servidores y perfil.

use super::*;

impl State {
    // ---------- amigos y privados ----------

    pub fn friend_add(&mut self, name: &str) {
        let name = name.trim().trim_start_matches('@');
        if name.is_empty() {
            return;
        }
        self.send(ClientMsg::FriendRequest { username: name.into() });
    }

    pub fn friend_accept(&mut self, id: Id) {
        self.send(ClientMsg::FriendAccept { user_id: id });
    }

    pub fn friend_remove(&mut self, id: Id) {
        self.send(ClientMsg::FriendRemove { user_id: id });
    }

    pub fn message_user(&mut self, user_id: Id) {
        if Some(user_id) == self.me_id() {
            return;
        }
        match self.dms.iter().find(|d| d.user.id == user_id) {
            Some(d) => {
                let ch = d.channel_id;
                self.open_dm(Some(ch));
            }
            None => self.send(ClientMsg::OpenDm { user_id }),
        }
    }

    pub fn call_user(&mut self, user_id: Id) {
        match self.dms.iter().find(|d| d.user.id == user_id).map(|d| d.channel_id) {
            Some(ch) => {
                self.open_dm(Some(ch));
                self.join_voice(ch);
            }
            None => {
                self.call_after_open = Some(user_id);
                self.send(ClientMsg::OpenDm { user_id });
            }
        }
    }

    pub fn call_current_dm(&mut self) {
        if let Some(ch) = self.current_dm {
            self.join_voice(ch);
        }
    }

    // ---------- servidores ----------

    pub fn create_guild(&mut self, name: &str) {
        match proto::clean_guild_name(name) {
            Ok(name) => {
                let template = self.guild_template();
                self.send(ClientMsg::CreateGuild { name, template })
            }
            Err(e) => self.toast(e.into()),
        }
    }

    pub fn join_guild(&mut self, code: &str) {
        let invite = code.trim().rsplit('/').next().unwrap_or("").to_owned();
        if invite.is_empty() {
            self.toast("Pega el código de invitación".into());
        } else {
            self.send(ClientMsg::JoinGuild { invite });
        }
    }

    pub fn create_channel(&mut self, name: &str, voice: bool) {
        let View::Guild(guild_id) = self.view else { return };
        let (kind, clean) = if voice {
            (ChannelKind::Voice, proto::clean_voice_name(name))
        } else {
            (ChannelKind::Text, proto::clean_channel_name(name))
        };
        match clean {
            Ok(name) => {
                let parent_id = self.adm.create_parent.take();
                self.send(ClientMsg::CreateChannel { guild_id, name, kind, parent_id })
            }
            Err(e) => self.toast(e.into()),
        }
    }

    pub fn rename_guild(&mut self, name: &str) {
        if let View::Guild(guild_id) = self.view {
            self.send(ClientMsg::GuildRename { guild_id, name: name.into() });
        }
    }

    pub fn new_invite(&mut self) {
        if let View::Guild(guild_id) = self.view {
            self.send(ClientMsg::NewInvite { guild_id });
        }
    }

    pub fn copy_invite(&mut self) {
        let View::Guild(g) = self.view else { return };
        let Some(code) = self.guild(g).map(|g| g.invite.clone()) else { return };
        let shown = if self.streamer_hide() { "••••••••".to_string() } else { code.clone() };
        if copy_to_clipboard(&code) {
            self.toast(format!("Invitación copiada: {shown}"));
        } else {
            self.toast(format!("Código de invitación: {shown}"));
        }
    }

    pub fn delete_channel(&mut self, channel_id: Id) {
        self.send(ClientMsg::ChannelDelete { channel_id });
    }

    pub fn leave_guild(&mut self) {
        if let View::Guild(guild_id) = self.view {
            self.send(ClientMsg::LeaveGuild { guild_id });
        }
    }

    pub fn delete_guild(&mut self) {
        if let View::Guild(guild_id) = self.view {
            self.send(ClientMsg::GuildDelete { guild_id });
        }
    }

    pub fn kick(&mut self, user_id: Id) {
        if let View::Guild(guild_id) = self.view {
            self.send(ClientMsg::Kick { guild_id, user_id });
        }
    }

    // ---------- perfil ----------

    pub fn set_status(&mut self, s: i32) {
        let status = match s {
            1 => Status::Idle,
            2 => Status::Dnd,
            3 => Status::Invisible,
            _ => Status::Online,
        };
        self.my_status = status;
        self.send(ClientMsg::SetPresence { status });
        self.refresh_me();
    }

    pub fn save_profile(&mut self, text: &str) {
        let avatar = self.me.as_ref().and_then(|m| m.avatar.clone());
        match proto::clean_status_text(text) {
            Ok(t) => {
                self.send(ClientMsg::SetProfile { status_text: t, avatar });
                self.toast("Perfil guardado".into());
            }
            Err(e) => self.toast(e.into()),
        }
    }

    pub fn change_avatar(&mut self) {
        let Some(token) = self.token.clone() else { return };
        let Some(path) = pick_file(true) else { return };
        let status_text = self.me.as_ref().map(|m| m.status_text.clone()).unwrap_or_default();
        let base = self.http.base();
        self.toast("Subiendo tu foto…".into());
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) if att.kind == AttachKind::Image => {
                        s.send(ClientMsg::SetProfile { status_text, avatar: Some(att.id) });
                        s.toast("¡Foto actualizada!".into());
                    }
                    Ok(_) => s.toast("Eso no es una imagen".into()),
                    Err(e) => s.toast(e),
                });
            });
        });
    }
}
