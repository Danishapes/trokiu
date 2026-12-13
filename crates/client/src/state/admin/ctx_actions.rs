//! Menú de clic derecho: lo que hace cada opción.

use super::*;

impl State {
    pub fn ctx_pick(&mut self, action: &str) {
        let Some((target, _, _)) = self.adm.ctx else { return };
        let gid = self.cur_guild();
        // Submenús y casillas: el menú sigue abierto
        match action {
            "back" => return self.ctx_page(CtxPage::Main),
            "roles" => return self.ctx_page(CtxPage::Roles),
            "move" => return self.ctx_page(CtxPage::Move),
            "timeout" => return self.ctx_page(CtxPage::Timeout),
            "notify" => return self.ctx_page(CtxPage::Notify),
            "mute" => return self.ctx_page(CtxPage::Mute),
            _ => {}
        }
        match target {
            CtxTarget::User(u) => {
                let name = self.users.get(&u).map(|x| x.username.clone()).unwrap_or_default();
                if let Some(rid) = action.strip_prefix("role:").and_then(|r| r.parse::<Id>().ok()) {
                    if let Some(g) = gid {
                        let on = !self.member(g, u).is_some_and(|m| m.roles.contains(&rid));
                        self.send(ClientMsg::MemberRole { guild_id: g, user_id: u, role_id: rid, on });
                        // Se ve marcado al instante; el servidor lo confirma enseguida
                        if let Some(m) = self.members.get_mut(&g).and_then(|l| l.iter_mut().find(|m| m.user.id == u)) {
                            if on { m.roles.push(rid) } else { m.roles.retain(|r| *r != rid) }
                        }
                        self.refresh_ctx();
                    }
                    return;
                }
                if let Some(c) = action.strip_prefix("move:").and_then(|c| c.parse::<Id>().ok()) {
                    self.send(ClientMsg::VoiceMove { user_id: u, channel_id: c });
                    return self.close_ctx();
                }
                if let Some(min) = action.strip_prefix("to:").and_then(|c| c.parse::<u32>().ok()) {
                    if let Some(g) = gid {
                        self.send(ClientMsg::Timeout { guild_id: g, user_id: u, minutes: min });
                    }
                    return self.close_ctx();
                }
                match action {
                    "smute" | "sdeaf" => {
                        if let (Some(g), Some(vc)) = (gid, self.voice_channel_of(u)) {
                            let vm = self.voice_members.get_mut(&vc).and_then(|l| l.iter_mut().find(|m| m.user.id == u));
                            if let Some(vm) = vm {
                                if action == "smute" {
                                    vm.server_mute = !vm.server_mute;
                                    let on = vm.server_mute;
                                    self.send(ClientMsg::ServerMute { guild_id: g, user_id: u, on });
                                } else {
                                    vm.server_deaf = !vm.server_deaf;
                                    let on = vm.server_deaf;
                                    self.send(ClientMsg::ServerDeafen { guild_id: g, user_id: u, on });
                                }
                            }
                            self.refresh_ctx();
                        }
                        return;
                    }
                    "lmute" => {
                        let muted = self.cfg.volumes.get(&u).is_some_and(|g| *g < 0.01);
                        self.set_user_volume(u, if muted { 100.0 } else { 0.0 });
                        self.refresh_ctx();
                        return;
                    }
                    _ => {}
                }
                self.close_ctx();
                match action {
                    "profile" => self.show_profile(u),
                    "mention" => self.insert_mention(&name),
                    "dm" => self.message_user(u),
                    "friend" => self.friend_add(&name),
                    "volume" => self.open_volume(u),
                    "disconnect" => self.send(ClientMsg::VoiceKick { user_id: u }),
                    "block" => {
                        if self.is_blocked(u) {
                            self.block_user(u, false);
                        } else {
                            self.confirm(
                                Prompt::Block(u),
                                &format!("¿Bloquear a {name}?"),
                                "Dejan de ser amigos, no te podrá escribir por privado y sus mensajes en los servidores se esconden.",
                                "Bloquear",
                            );
                        }
                    }
                    "untimeout" => {
                        if let Some(g) = gid {
                            self.send(ClientMsg::Timeout { guild_id: g, user_id: u, minutes: 0 });
                        }
                    }
                    "group-kick" => {
                        if let Some(ch) = self.current_dm {
                            self.confirm(Prompt::GroupKick { channel: ch, user: u }, &format!("¿Quitar a {name} del grupo?"), "Deja de ver el grupo y sus mensajes. Lo puedes volver a meter después.", "Quitar del grupo");
                        }
                    }
                    "group-owner" => {
                        if let Some(ch) = self.current_dm {
                            self.send(ClientMsg::GroupOwner { channel_id: ch, user_id: u });
                            self.toast(format!("{name} es ahora el dueño del grupo"));
                        }
                    }
                    "transfer" => {
                        if let Some(g) = gid {
                            self.confirm(
                                Prompt::Transfer { guild: g, user: u },
                                &format!("¿Ceder el servidor a {name}?"),
                                "Pasa a ser el dueño, con todos los permisos. Tú sigues como miembro y no lo puedes deshacer.",
                                "Ceder el servidor",
                            );
                        }
                    }
                    "kick" => {
                        if let Some(g) = gid {
                            self.confirm(
                                Prompt::Kick { guild: g, user: u },
                                &format!("¿Expulsar a {name}?"),
                                "Sale del servidor. Puede volver a entrar si tiene la invitación.",
                                "Expulsar",
                            );
                        }
                    }
                    "nick" => {
                        if let Some(g) = gid {
                            let cur = self.member(g, u).and_then(|m| m.nick.clone()).unwrap_or_default();
                            let title = if Some(u) == self.me_id() { "Tu apodo en este servidor".to_string() } else { format!("Apodo de {name}") };
                            self.ask(Prompt::Nick { guild: g, user: u }, &title, "Déjalo vacío para quitar el apodo.", &cur, &name, "Guardar", false);
                        }
                    }
                    "ban" => {
                        if let Some(g) = gid {
                            self.ask(
                                Prompt::Ban { guild: g, user: u },
                                &format!("¿Banear a {name}?"),
                                "Sale del servidor y no puede volver a entrar (hasta que quites el baneo en Ajustes del servidor).",
                                "",
                                "Motivo (opcional)",
                                "Banear",
                                true,
                            );
                        }
                    }
                    _ => {}
                }
            }
            CtxTarget::Channel(c) => {
                self.close_ctx();
                if let Some(min) = action.strip_prefix("mute:").and_then(|m| m.parse::<i64>().ok()) {
                    return self.mute_channel_for(c, min);
                }
                match action {
                    "unmute" => self.unmute_channel(c),
                    "read" => self.channel_mark_read(c),
                    "join" => self.join_voice(c),
                    "edit" => self.open_channel_edit(c),
                    "up" | "down" => self.send(ClientMsg::ChannelMove { channel_id: c, up: action == "up" }),
                    "delete" => {
                        let n = self.channel_name(c).map(|x| x.0).unwrap_or_default();
                        self.confirm(Prompt::DeleteChannel(c), &format!("¿Borrar {n}?"), "Se borran el canal y todos sus mensajes. No se puede deshacer.", "Borrar canal");
                    }
                    _ => {}
                }
            }
            CtxTarget::Category(c) => {
                self.close_ctx();
                match action {
                    "collapse" => self.category_toggle(c),
                    "add" => self.category_add(c),
                    "rename" => {
                        let cur = gid
                            .and_then(|g| self.guild(g))
                            .and_then(|g| g.categories.iter().find(|x| x.id == c))
                            .map(|x| x.name.clone())
                            .unwrap_or_default();
                        self.ask(Prompt::RenameCategory(c), "Renombrar categoría", "", &cur, "Nombre de la categoría", "Guardar", false);
                    }
                    "up" | "down" => self.send(ClientMsg::CategoryMove { category_id: c, up: action == "up" }),
                    "delete" => self.confirm(
                        Prompt::DeleteCategory(c),
                        "¿Borrar la categoría?",
                        "Sus canales NO se borran: quedan sueltos arriba de la lista.",
                        "Borrar categoría",
                    ),
                    _ => {}
                }
            }
            CtxTarget::Guild(g) => {
                if action == "no-everyone" {
                    self.toggle_no_everyone(g);
                    self.refresh_ctx();
                    return;
                }
                if action == "no-roles" {
                    self.toggle_no_role_mentions(g);
                    self.refresh_ctx();
                    return;
                }
                if let Some(min) = action.strip_prefix("mute:").and_then(|m| m.parse::<i64>().ok()) {
                    self.close_ctx();
                    return self.mute_guild_for(g, min);
                }
                if action == "unmute" {
                    self.close_ctx();
                    return self.unmute_guild(g);
                }
                if let Some(level) = action.strip_prefix("notify:").and_then(|l| l.parse::<u8>().ok()) {
                    if level == 0 {
                        self.cfg.guild_notify.remove(&g);
                    } else {
                        self.cfg.guild_notify.insert(g, level);
                    }
                    self.save_config();
                    self.refresh_guild_header();
                    self.refresh_ctx();
                    return;
                }
                self.close_ctx();
                match action {
                    "read-all" => {
                        let chans: Vec<Id> = self.guild(g).map(|x| x.channels.iter().map(|c| c.id).collect()).unwrap_or_default();
                        for c in chans {
                            self.read_now(c);
                        }
                        self.refresh_guilds();
                        self.refresh_side_items();
                        self.refresh_badges();
                    }
                    "invite" => {
                        if let Some(inv) = self.guild(g).map(|x| x.invite.clone()) {
                            if copy_to_clipboard(&inv) {
                                let shown = if self.streamer_hide() { "••••••••".to_string() } else { inv };
                                self.toast(format!("Invitación copiada: {shown}"));
                            }
                        }
                    }
                    "settings" => {
                        self.open_guild(g);
                        self.open_guild_settings();
                    }
                    "new-channel" => {
                        self.open_guild(g);
                        self.category_add(-1);
                    }
                    "new-category" => {
                        self.open_guild(g);
                        self.create_category();
                    }
                    "leave" => {
                        self.open_guild(g);
                        if let Some(ui) = self.ui() {
                            ui.global::<AppState>().set_dialog(5);
                        }
                    }
                    _ => {}
                }
            }
            CtxTarget::Dm(c) => {
                self.close_ctx();
                if let Some(min) = action.strip_prefix("mute:").and_then(|m| m.parse::<i64>().ok()) {
                    return self.mute_channel_for(c, min);
                }
                match action {
                    "unmute" => self.unmute_channel(c),
                    "read" => self.channel_mark_read(c),
                    "close" => self.close_dm(c),
                    "profile" => {
                        if let Some(u) = self.dms.iter().find(|d| d.channel_id == c).map(|d| d.user.id) {
                            self.show_profile(u);
                        }
                    }
                    _ => {}
                }
            }
            CtxTarget::Message(id) => {
                self.close_ctx();
                let author = self.find_msg(id).map(|m| (m.author.id, m.author.username.clone()));
                match action {
                    "reply" => self.start_reply(id),
                    "thread" => self.open_thread(id),
                    "forward" => self.open_forward(id),
                    "copy" => self.copy_message(id),
                    "link" => self.copy_message_link(id),
                    "unread" => self.mark_unread(id),
                    "pin" => self.pin_message(id),
                    "edit" => self.start_edit(id),
                    "delete" => self.delete_message(id),
                    "profile" => {
                        if let Some((a, _)) = author {
                            self.show_profile(a);
                        }
                    }
                    "mention" => {
                        if let Some((_, n)) = author {
                            self.insert_mention(&n);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub(in crate::state) fn ctx_page(&mut self, page: CtxPage) {
        self.adm.page = page;
        self.refresh_ctx();
    }

    pub(in crate::state) fn insert_mention(&mut self, username: &str) {
        let Some(ui) = self.ui() else { return };
        let mut d = ui.global::<AppState>().get_draft().to_string();
        if !d.is_empty() && !d.ends_with(' ') {
            d.push(' ');
        }
        d.push_str(&format!("@{username} "));
        ui.global::<AppState>().set_draft(d.into());
        ui.invoke_focus_composer();
    }
}
