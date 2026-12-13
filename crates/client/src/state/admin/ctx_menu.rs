//! Menú de clic derecho: qué opciones salen para cada cosa.

use super::*;

impl State {
    // ---------- menú de clic derecho ----------

    pub fn open_ctx(&mut self, kind: &str, id: Id, x: f32, y: f32) {
        let target = match kind {
            "user" => CtxTarget::User(id),
            "channel" => CtxTarget::Channel(id),
            "category" => CtxTarget::Category(id),
            "guild" => CtxTarget::Guild(id),
            "message" => CtxTarget::Message(id),
            "dm" => CtxTarget::Dm(id),
            _ => return,
        };
        self.adm.ctx = Some((target, x, y));
        self.adm.page = CtxPage::Main;
        self.refresh_ctx();
        if let Some(ui) = self.ui() {
            if self.adm.m_ctx.row_count() == 0 {
                return;
            }
            ui.global::<AppState>().set_ctx_x(x);
            ui.global::<AppState>().set_ctx_y(y);
            ui.global::<AppState>().set_ctx_open(true);
        }
    }

    pub(in crate::state) fn close_ctx(&mut self) {
        self.adm.ctx = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_ctx_open(false);
        }
    }

    /// Vuelve a armar el menú abierto (p. ej. al marcar una casilla).
    pub(in crate::state) fn refresh_ctx(&self) {
        let Some((target, _, _)) = self.adm.ctx else { return };
        let items = match target {
            CtxTarget::User(u) => self.user_menu(u),
            CtxTarget::Channel(c) => self.channel_menu(c),
            CtxTarget::Category(c) => self.category_menu(c),
            CtxTarget::Guild(g) => self.guild_ctx_menu(g),
            CtxTarget::Message(m) => self.message_menu(m),
            CtxTarget::Dm(c) => self.dm_menu(c),
        };
        self.adm.m_ctx.set_vec(items);
    }

    pub(in crate::state) fn user_menu(&self, u: Id) -> Vec<CtxItem> {
        let me = self.me_id();
        let is_me = me == Some(u);
        let gid = self.cur_guild();
        let name = self.display_name(gid, u, "");
        let mut v = Vec::new();
        match self.adm.page {
            CtxPage::Roles => {
                let Some(g) = gid.and_then(|g| self.guild(g)) else { return v };
                v.push(ctx("back", "‹ Volver", 6));
                v.push(ctx("", "ROLES", 5));
                let mine = self.member(g.id, u).map(|m| m.roles.clone()).unwrap_or_default();
                let my_top = me.map(|m| self.top(g.id, m)).unwrap_or(0);
                for r in &g.roles {
                    if r.position >= my_top {
                        continue;
                    }
                    let mut it = check(&format!("role:{}", r.id), &r.name, mine.contains(&r.id));
                    if r.color != 0 {
                        it.dot = rgb(r.color);
                    }
                    v.push(it);
                }
                if v.len() == 2 {
                    v.push(ctx("", "No hay roles que puedas dar", 5));
                }
                return v;
            }
            CtxPage::Move => {
                let Some(g) = gid.and_then(|g| self.guild(g)) else { return v };
                v.push(ctx("back", "‹ Volver", 6));
                v.push(ctx("", "MOVER A", 5));
                let here = self.voice_channel_of(u);
                for c in g.channels.iter().filter(|c| c.kind == ChannelKind::Voice && Some(c.id) != here) {
                    v.push(ctx(&format!("move:{}", c.id), &c.name, 0));
                }
                return v;
            }
            CtxPage::Timeout => {
                v.push(ctx("back", "‹ Volver", 6));
                v.push(ctx("", "AISLAR POR", 5));
                for (min, label) in [(1, "60 segundos"), (5, "5 minutos"), (10, "10 minutos"), (60, "1 hora"), (1440, "1 día"), (10080, "1 semana")] {
                    v.push(ctx(&format!("to:{min}"), label, 0));
                }
                return v;
            }
            CtxPage::Notify | CtxPage::Mute | CtxPage::Main => {}
        }
        v.push(ctx("", &name, 5));
        v.push(ctx("profile", "Perfil", 0));
        if !is_me && self.chat_channel().is_some() {
            v.push(ctx("mention", "Mención", 0));
        }
        if !is_me {
            v.push(ctx("dm", "Mensaje", 0));
            if !self.friends.iter().any(|f| f.user.id == u) {
                v.push(ctx("friend", "Añadir amigo", 0));
            }
            v.push(ctx("block", if self.is_blocked(u) { "Desbloquear" } else { "Bloquear" }, if self.is_blocked(u) { 0 } else { 1 }));
        }
        // Voz: solo si los dos están en la misma sala
        let in_voice = self.voice_channel_of(u);
        if !is_me && in_voice.is_some() && in_voice == self.my_voice {
            v.push(sep());
            let muted = self.cfg.volumes.get(&u).is_some_and(|g| *g < 0.01);
            v.push(check("lmute", "Silenciar (solo para ti)", muted));
            v.push(ctx("volume", "Volumen…", 0));
        }
        // Grupo abierto del que eres dueño: sacar o pasarle el grupo
        if let Some(grp) = self.current_dm.and_then(|c| self.dms.iter().find(|d| d.channel_id == c)).and_then(|d| d.group.as_ref()) {
            if !is_me && me == Some(grp.owner) && grp.members.iter().any(|m| m.id == u) {
                v.push(sep());
                v.push(ctx("group-owner", "Hacer dueño del grupo", 0));
                v.push(ctx("group-kick", &format!("Quitar a {name} del grupo"), 1));
            }
        }
        let Some(g) = gid.and_then(|g| self.guild(g)) else { return v };
        if self.member(g.id, u).is_none() && !self.members.get(&g.id).is_some_and(|l| l.is_empty()) && !in_voice.is_some() {
            return v;
        }
        let p = g.perms;
        let above = self.outranks(g.id, u);
        let mut admin = Vec::new();
        if (is_me && p & perm::CHANGE_NICK != 0) || (p & perm::MANAGE_NICKS != 0 && above) {
            admin.push(ctx("nick", if is_me { "Cambiar mi apodo" } else { "Cambiar apodo" }, 0));
        }
        if p & perm::MANAGE_ROLES != 0 && !g.roles.is_empty() {
            admin.push(ctx("roles", "Roles", 4));
        }
        if !admin.is_empty() {
            v.push(sep());
            v.extend(admin);
        }
        // Moderación de voz (si está en una sala de este servidor)
        if let Some(vc) = in_voice.filter(|c| g.channels.iter().any(|x| x.id == *c)) {
            let vm = self.voice_members.get(&vc).and_then(|l| l.iter().find(|m| m.user.id == u));
            let mut vmod = Vec::new();
            let cp = self.cperms(vc);
            if cp & perm::MOVE_MEMBERS != 0 && (above || is_me) {
                vmod.push(ctx("move", "Mover a", 4));
            }
            if cp & perm::MUTE_MEMBERS != 0 && (above || is_me) {
                vmod.push(check("smute", "Silenciar en el servidor", vm.is_some_and(|m| m.server_mute)));
            }
            if cp & perm::DEAFEN_MEMBERS != 0 && (above || is_me) {
                vmod.push(check("sdeaf", "Ensordecer en el servidor", vm.is_some_and(|m| m.server_deaf)));
            }
            if cp & perm::MOVE_MEMBERS != 0 && (above || is_me) {
                vmod.push(ctx("disconnect", "Desconectar de la voz", 1));
            }
            if !vmod.is_empty() {
                v.push(sep());
                v.extend(vmod);
            }
        }
        if !is_me && above {
            let mut danger = Vec::new();
            if p & perm::TIMEOUT != 0 {
                let until = self.member(g.id, u).map(|m| m.timeout_until).unwrap_or(0);
                if until > now_ms() {
                    danger.push(ctx("untimeout", "Quitar aislamiento", 0));
                } else {
                    danger.push(ctx("timeout", &format!("Aislar a {name}"), 4));
                }
            }
            if p & perm::KICK != 0 {
                danger.push(ctx("kick", &format!("Expulsar a {name}"), 1));
            }
            if p & perm::BAN != 0 {
                danger.push(ctx("ban", &format!("Banear a {name}"), 1));
            }
            if me == Some(g.owner_id) {
                danger.push(ctx("transfer", "Ceder el servidor", 1));
            }
            if !danger.is_empty() {
                v.push(sep());
                v.extend(danger);
            }
        }
        v
    }

    pub(in crate::state) fn voice_channel_of(&self, u: Id) -> Option<Id> {
        self.voice_members.iter().find(|(_, l)| l.iter().any(|m| m.user.id == u)).map(|(c, _)| *c)
    }

    pub(in crate::state) fn channel_menu(&self, c: Id) -> Vec<CtxItem> {
        let mut v = Vec::new();
        let Some((name, kind, Some(g))) = self.channel_name(c) else { return v };
        if self.adm.page == CtxPage::Mute {
            return mute_page("SILENCIAR CANAL");
        }
        let p = self.cperms(c);
        if kind == ChannelKind::Text {
            v.push(ctx("read", "Marcar como leído", 0));
            if self.cfg.muted_channels.contains(&c) {
                let hint = crate::state::mutes::until_text(self.cfg.mute_until.get(&c).copied().unwrap_or(0));
                v.push(ctx("unmute", &if hint.is_empty() { "Dejar de silenciar".to_owned() } else { format!("Dejar de silenciar ({hint})") }, 0));
            } else {
                v.push(ctx("mute", "Silenciar canal", 4));
            }
        } else if self.my_voice != Some(c) {
            v.push(ctx("join", "Entrar a la voz", 0));
        }
        if p & perm::MANAGE_CHANNELS != 0 {
            v.push(sep());
            v.push(ctx("edit", "Editar canal", 0));
            v.push(ctx("up", "Subir", 0));
            v.push(ctx("down", "Bajar", 0));
            v.push(sep());
            v.push(ctx("delete", &format!("Borrar {}", if kind == ChannelKind::Voice { name } else { format!("#{name}") }), 1));
        }
        let _ = g;
        v
    }

    pub(in crate::state) fn category_menu(&self, c: Id) -> Vec<CtxItem> {
        let mut v = vec![ctx("collapse", if self.cfg.collapsed.contains(&c) { "Expandir" } else { "Contraer" }, 0)];
        if self.cur_guild().is_some_and(|g| self.gperms(g) & perm::MANAGE_CHANNELS != 0) {
            v.push(sep());
            v.push(ctx("add", "Crear canal aquí", 0));
            v.push(ctx("rename", "Renombrar categoría", 0));
            v.push(ctx("up", "Subir", 0));
            v.push(ctx("down", "Bajar", 0));
            v.push(sep());
            v.push(ctx("delete", "Borrar categoría", 1));
        }
        v
    }

    pub(in crate::state) fn guild_ctx_menu(&self, gid: Id) -> Vec<CtxItem> {
        let Some(g) = self.guild(gid) else { return Vec::new() };
        let mut v = Vec::new();
        if self.adm.page == CtxPage::Mute {
            return mute_page("SILENCIAR SERVIDOR");
        }
        if self.adm.page == CtxPage::Notify {
            v.push(ctx("back", "‹ Volver", 6));
            let cur = self.cfg.guild_notify.get(&gid).copied().unwrap_or(0);
            for (i, n) in ["Todos los mensajes", "Solo @menciones", "Nada"].into_iter().enumerate() {
                v.push(check(&format!("notify:{i}"), n, cur == i as u8));
            }
            v.push(sep());
            v.push(check("no-everyone", "Ignorar @everyone y @here", self.cfg.no_everyone.contains(&gid)));
            v.push(check("no-roles", "Ignorar menciones de rol", self.cfg.no_role_mentions.contains(&gid)));
            return v;
        }
        v.push(ctx("", &g.name, 5));
        v.push(ctx("read-all", "Marcar todo como leído", 0));
        v.push(ctx("notify", "Avisos", 4));
        if let Some(until) = self.cfg.muted_guilds.get(&gid) {
            let hint = crate::state::mutes::until_text(*until);
            v.push(ctx("unmute", &if hint.is_empty() { "Dejar de silenciar".to_owned() } else { format!("Dejar de silenciar ({hint})") }, 0));
        } else {
            v.push(ctx("mute", "Silenciar servidor", 4));
        }
        if !g.invite.is_empty() {
            v.push(ctx("invite", "Copiar invitación", 0));
        }
        let p = g.perms;
        if p & (perm::MANAGE_ROLES | perm::BAN | perm::KICK | perm::MANAGE_NICKS | perm::TIMEOUT | perm::MANAGE_GUILD | perm::MANAGE_EMOJIS) != 0 {
            v.push(sep());
            v.push(ctx("settings", "Ajustes del servidor", 0));
        }
        if p & perm::MANAGE_CHANNELS != 0 {
            v.push(ctx("new-channel", "Crear canal", 0));
            v.push(ctx("new-category", "Crear categoría", 0));
        }
        if Some(g.owner_id) != self.me_id() {
            v.push(sep());
            v.push(ctx("leave", "Salir del servidor", 1));
        }
        v
    }

    pub(in crate::state) fn dm_menu(&self, ch: Id) -> Vec<CtxItem> {
        if self.adm.page == CtxPage::Mute {
            return mute_page("SILENCIAR CONVERSACIÓN");
        }
        let Some(d) = self.dms.iter().find(|d| d.channel_id == ch) else { return Vec::new() };
        let title = match &d.group {
            Some(g) => self.group_title(g),
            None => d.user.username.clone(),
        };
        let mut v = vec![ctx("", &title, 5)];
        if self.unread.contains_key(&ch) {
            v.push(ctx("read", "Marcar como leído", 0));
        }
        if d.group.is_none() {
            v.push(ctx("profile", "Perfil", 0));
        }
        if self.cfg.muted_channels.contains(&ch) {
            let hint = crate::state::mutes::until_text(self.cfg.mute_until.get(&ch).copied().unwrap_or(0));
            v.push(ctx("unmute", &if hint.is_empty() { "Dejar de silenciar".to_owned() } else { format!("Dejar de silenciar ({hint})") }, 0));
        } else {
            v.push(ctx("mute", "Silenciar conversación", 4));
        }
        v.push(sep());
        v.push(ctx("close", "Cerrar conversación", 0));
        v
    }

    pub(in crate::state) fn message_menu(&self, id: Id) -> Vec<CtxItem> {
        let Some(m) = self.find_msg(id) else { return Vec::new() };
        let me = self.me_id();
        let mine = me == Some(m.author.id);
        let p = if self.view == View::Home { u64::MAX } else { self.cperms(m.channel_id) };
        let mut v = Vec::new();
        if p & perm::SEND != 0 {
            v.push(ctx("reply", "Responder", 0));
        }
        if !m.content.is_empty() {
            v.push(ctx("copy", "Copiar texto", 0));
        }
        if mine || p & perm::MANAGE_MESSAGES != 0 {
            v.push(ctx("pin", if m.pinned { "Quitar de fijados" } else { "Fijar mensaje" }, 0));
        }
        if mine {
            v.push(ctx("edit", "Editar mensaje", 0));
        }
        // Hilos: solo en canales de texto de un servidor (no dentro de otro hilo)
        let in_channel = self.guilds.iter().any(|g| g.channels.iter().any(|c| c.id == m.channel_id && c.kind == ChannelKind::Text));
        if m.thread.is_some() {
            v.push(ctx("thread", "Abrir hilo", 0));
        } else if in_channel && p & perm::SEND != 0 {
            v.push(ctx("thread", "Crear hilo", 0));
        }
        v.push(ctx("link", "Copiar enlace del mensaje", 0));
        v.push(ctx("unread", "Marcar como no leído", 0));
        v.push(ctx("forward", "Reenviar", 0));
        v.push(sep());
        v.push(ctx("profile", "Perfil del autor", 0));
        if !mine && p & perm::SEND != 0 {
            v.push(ctx("mention", "Mención", 0));
        }
        if mine || p & perm::MANAGE_MESSAGES != 0 {
            v.push(sep());
            v.push(ctx("delete", "Borrar mensaje", 1));
        }
        v
    }
}

/// Submenú de silenciar: cuánto tiempo.
fn mute_page(title: &str) -> Vec<CtxItem> {
    let mut v = vec![ctx("back", "‹ Volver", 6), ctx("", title, 5)];
    for (min, label) in crate::state::mutes::MUTE_TIMES {
        v.push(ctx(&format!("mute:{min}"), label, 0));
    }
    v
}
