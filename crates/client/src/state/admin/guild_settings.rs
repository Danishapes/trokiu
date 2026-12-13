//! Preguntas con campo de texto y ajustes del servidor (roles, miembros, baneos).

use super::*;

impl State {
    // ---------- pregunta con un campo de texto ----------

    #[allow(clippy::too_many_arguments)]
    pub(in crate::state) fn ask(&mut self, p: Prompt, title: &str, desc: &str, value: &str, placeholder: &str, ok: &str, danger: bool) {
        let Some(ui) = self.ui() else { return };
        self.adm.prompt = Some(p);
        ui.global::<AppState>().set_prompt_title(title.into());
        ui.global::<AppState>().set_prompt_desc(desc.into());
        ui.global::<AppState>().set_prompt_value(value.into());
        ui.global::<AppState>().set_prompt_placeholder(placeholder.into());
        ui.global::<AppState>().set_prompt_ok(ok.into());
        ui.global::<AppState>().set_prompt_danger(danger);
        ui.global::<AppState>().set_prompt_input(true);
        ui.global::<AppState>().set_prompt_open(true);
    }

    /// Pregunta de sí/no (sin campo de texto).
    pub(in crate::state) fn confirm(&mut self, p: Prompt, title: &str, desc: &str, ok: &str) {
        self.ask(p, title, desc, "", "", ok, true);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_prompt_input(false);
        }
    }

    pub fn prompt_submit(&mut self, value: &str) {
        let Some(p) = self.adm.prompt.take() else { return };
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_prompt_open(false);
        }
        let v = value.trim().to_owned();
        match p {
            Prompt::Nick { guild, user } => self.send(ClientMsg::SetNick { guild_id: guild, user_id: user, nick: v }),
            Prompt::Ban { guild, user } => self.send(ClientMsg::Ban { guild_id: guild, user_id: user, reason: v }),
            Prompt::NewCategory(g) => {
                if !v.is_empty() {
                    self.send(ClientMsg::CategoryCreate { guild_id: g, name: v });
                }
            }
            Prompt::RenameCategory(c) => {
                if !v.is_empty() {
                    self.send(ClientMsg::CategoryRename { category_id: c, name: v });
                }
            }
            Prompt::DeleteChannel(c) => self.delete_channel(c),
            Prompt::DeleteCategory(c) => self.send(ClientMsg::CategoryDelete { category_id: c }),
            Prompt::Kick { guild, user } => self.send(ClientMsg::Kick { guild_id: guild, user_id: user }),
            Prompt::ThreadName(mid) => self.send(ClientMsg::ThreadCreate { message_id: mid, name: v }),
            Prompt::EmojiName { guild, path } => {
                if !v.is_empty() {
                    self.upload_emoji(guild, path, v);
                }
            }
            Prompt::SoundName { guild, path } => {
                if !v.is_empty() {
                    self.upload_sound(guild, path, v);
                }
            }
            Prompt::GroupLeave(ch) => self.send(ClientMsg::GroupLeave { channel_id: ch }),
            Prompt::GroupRename(ch) => self.send(ClientMsg::GroupRename { channel_id: ch, name: v }),
            Prompt::Block(u) => self.block_user(u, true),
            Prompt::Transfer { guild, user } => self.send(ClientMsg::GuildTransfer { guild_id: guild, user_id: user }),
            Prompt::GroupKick { channel, user } => self.send(ClientMsg::GroupKick { channel_id: channel, user_id: user }),
        }
    }

    // ---------- ajustes del servidor ----------

    pub fn open_guild_settings(&mut self) {
        let Some(g) = self.cur_guild() else { return };
        self.adm.gs_guild = Some(g);
        self.adm.gs_role = None;
        self.adm.bans.clear();
        if self.gperms(g) & perm::BAN != 0 {
            self.send(ClientMsg::Bans { guild_id: g });
        }
        if !self.members.contains_key(&g) {
            self.send(ClientMsg::Members { guild_id: g });
        }
        // Abre en "Vista general" (ícono, banner y descripción)
        let tab = 5;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_gs_tab(tab);
            ui.global::<AppState>().set_gs_role(-1);
            ui.global::<AppState>().set_gs_open(true);
        }
        self.refresh_gs_roles();
        self.refresh_gs_members();
        self.refresh_gs_bans();
        self.refresh_gs_emojis(Some(g));
        self.refresh_gs_sounds(Some(g));
    }

    pub fn gs_tab_changed(&mut self, tab: i32) {
        if tab == 3 {
            self.refresh_gs_emojis(self.adm.gs_guild);
        }
        if tab == 4 {
            self.refresh_gs_sounds(self.adm.gs_guild);
        }
        if tab == 2 {
            if let Some(g) = self.adm.gs_guild {
                self.send(ClientMsg::Bans { guild_id: g });
            }
        }
    }

    pub(in crate::state) fn gs_role_editable(&self, g: &Guild, role: Option<&Role>) -> bool {
        let Some(me) = self.me_id() else { return false };
        if g.perms & perm::MANAGE_ROLES == 0 {
            return false;
        }
        match role {
            None => true, // @everyone
            Some(r) => g.owner_id == me || r.position < self.top(g.id, me),
        }
    }

    pub(in crate::state) fn refresh_gs_roles(&self) {
        let Some(g) = self.adm.gs_guild.and_then(|g| self.guild(g)) else { return };
        let members = self.members.get(&g.id);
        let mut items: Vec<RoleItem> = g
            .roles
            .iter()
            .map(|r| RoleItem {
                id: r.id as i32,
                name: r.name.as_str().into(),
                color: rgb(r.color),
                has_color: r.color != 0,
                editable: self.gs_role_editable(g, Some(r)),
                count: members.map(|l| l.iter().filter(|m| m.roles.contains(&r.id)).count() as i32).unwrap_or(0),
                on: false,
            })
            .collect();
        items.push(RoleItem {
            id: 0,
            name: "@everyone".into(),
            color: Color::from_rgb_u8(0x99, 0xaa, 0xb5),
            has_color: false,
            editable: self.gs_role_editable(g, None),
            count: -1,
            on: false,
        });
        self.adm.m_gs_roles.set_vec(items);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_gs_role(self.adm.gs_role.map_or(-1, |r| r as i32));
        }
    }

    pub fn gs_select_role(&mut self, id: Id) {
        let Some(g) = self.adm.gs_guild.and_then(|g| self.guild(g)).cloned() else { return };
        let Some(ui) = self.ui() else { return };
        let role = g.roles.iter().find(|r| r.id == id);
        if id != 0 && role.is_none() {
            return;
        }
        self.adm.gs_role = Some(id);
        self.adm.gs_perms = role.map(|r| r.perms).unwrap_or(g.everyone_perms);
        ui.global::<AppState>().set_gs_role(id as i32);
        ui.global::<AppState>().set_gs_role_everyone(id == 0);
        ui.global::<AppState>().set_gs_role_editable(self.gs_role_editable(&g, role));
        ui.global::<AppState>().set_gs_role_name(role.map(|r| r.name.clone()).unwrap_or_default().into());
        ui.global::<AppState>().set_gs_role_has_color(role.is_some_and(|r| r.color != 0));
        ui.global::<AppState>().set_gs_role_color(role.map(|r| rgb(r.color)).unwrap_or(Color::from_rgb_u8(0x99, 0xaa, 0xb5)));
        ui.global::<AppState>().set_gs_role_hoist(role.is_some_and(|r| r.hoist));
        self.refresh_gs_perms();
    }

    pub(in crate::state) fn refresh_gs_perms(&self) {
        let items: Vec<PermItem> = perm::LIST
            .iter()
            .enumerate()
            .map(|(i, (bit, name, desc))| PermItem {
                index: i as i32,
                name: (*name).into(),
                desc: (*desc).into(),
                on: self.adm.gs_perms & bit != 0,
            })
            .collect();
        self.adm.m_gs_perms.set_vec(items);
    }

    pub fn gs_toggle_perm(&mut self, index: i32) {
        if let Some((bit, _, _)) = perm::LIST.get(index as usize) {
            self.adm.gs_perms ^= bit;
            self.refresh_gs_perms();
        }
    }

    pub fn gs_create_role(&mut self) {
        let Some(g) = self.adm.gs_guild else { return };
        self.adm.gs_pick_new = true;
        self.send(ClientMsg::RoleCreate { guild_id: g, name: "rol nuevo".into() });
    }

    pub fn gs_save_role(&mut self) {
        let (Some(g), Some(rid), Some(ui)) = (self.adm.gs_guild, self.adm.gs_role, self.ui()) else { return };
        if rid == 0 {
            self.send(ClientMsg::EveryonePerms { guild_id: g, perms: self.adm.gs_perms });
        } else {
            let Some(old) = self.guild(g).and_then(|x| x.roles.iter().find(|r| r.id == rid)).cloned() else { return };
            let name = ui.global::<AppState>().get_gs_role_name().trim().to_string();
            if name.is_empty() {
                return self.toast("Ponle un nombre al rol".into());
            }
            let color = if ui.global::<AppState>().get_gs_role_has_color() { to_rgb(ui.global::<AppState>().get_gs_role_color()) } else { 0 };
            self.send(ClientMsg::RoleUpdate {
                guild_id: g,
                role: Role { name, color, perms: self.adm.gs_perms, hoist: ui.global::<AppState>().get_gs_role_hoist(), ..old },
            });
        }
        self.toast("Cambios guardados".into());
    }

    pub fn gs_delete_role(&mut self) {
        let (Some(g), Some(rid)) = (self.adm.gs_guild, self.adm.gs_role) else { return };
        if rid > 0 {
            self.send(ClientMsg::RoleDelete { guild_id: g, role_id: rid });
            self.adm.gs_role = None;
            if let Some(ui) = self.ui() {
                ui.global::<AppState>().set_gs_role(-1);
            }
        }
    }

    pub fn gs_move_role(&mut self, id: Id, up: bool) {
        if let Some(g) = self.adm.gs_guild {
            self.send(ClientMsg::RoleMove { guild_id: g, role_id: id, up });
        }
    }

    pub(in crate::state) fn refresh_gs_members(&self) {
        let Some(g) = self.adm.gs_guild.and_then(|g| self.guild(g)) else { return };
        let mut list: Vec<&Member> = self.members.get(&g.id).map(|l| l.iter().collect()).unwrap_or_default();
        list.sort_by_key(|m| self.display_name(Some(g.id), m.user.id, &m.user.username).to_lowercase());
        let items: Vec<PersonItem> = list
            .into_iter()
            .map(|m| {
                let mut p = self.member_person(g.id, m, self.user_status(m.user.id));
                let roles: Vec<&str> =
                    g.roles.iter().filter(|r| m.roles.contains(&r.id)).map(|r| r.name.as_str()).collect();
                p.status_text = if roles.is_empty() { "sin roles".into() } else { roles.join(" · ").into() };
                if m.nick.is_some() {
                    p.status_text = format!("@{} · {}", m.user.username, p.status_text).into();
                }
                p
            })
            .collect();
        self.adm.m_gs_members.set_vec(items);
    }

    pub(in crate::state) fn refresh_gs_bans(&self) {
        let items: Vec<PersonItem> = self
            .adm
            .bans
            .iter()
            .map(|b| {
                let mut p = self.person(&b.user, Status::Offline, 0, 0, 0);
                p.status = -1;
                p.status_text = if b.reason.is_empty() { "sin motivo".into() } else { b.reason.as_str().into() };
                p
            })
            .collect();
        self.adm.m_gs_bans.set_vec(items);
    }

    pub(in crate::state) fn on_bans(&mut self, guild_id: Id, bans: Vec<BanEntry>) {
        if self.adm.gs_guild == Some(guild_id) {
            self.adm.bans = bans;
            self.refresh_gs_bans();
        }
    }

    pub fn gs_unban(&mut self, user: Id) {
        if let Some(g) = self.adm.gs_guild {
            self.send(ClientMsg::Unban { guild_id: g, user_id: user });
        }
    }

    /// Llegó el servidor actualizado: rehacer lo que dependa de él.
    pub(in crate::state) fn after_guild_update(&mut self, gid: Id) {
        if self.adm.gs_guild == Some(gid) {
            if self.adm.gs_pick_new {
                self.adm.gs_pick_new = false;
                if let Some(newest) = self.guild(gid).and_then(|g| g.roles.iter().map(|r| r.id).max()) {
                    self.refresh_gs_roles();
                    self.gs_select_role(newest);
                }
            }
            if let Some(r) = self.adm.gs_role {
                if r != 0 && !self.guild(gid).is_some_and(|g| g.roles.iter().any(|x| x.id == r)) {
                    self.adm.gs_role = None;
                }
            }
            self.refresh_gs_emojis(Some(gid));
            self.refresh_gs_sounds(Some(gid));
            self.refresh_gs_roles();
            self.refresh_gs_members();
            // Si ya no puedes gestionar nada, se cierra
            if self.gperms(gid) & (perm::MANAGE_ROLES | perm::BAN | perm::KICK | perm::MANAGE_NICKS | perm::TIMEOUT | perm::MANAGE_GUILD) == 0 {
                self.adm.gs_guild = None;
                if let Some(ui) = self.ui() {
                    ui.global::<AppState>().set_gs_open(false);
                }
            }
        }
        if let Some(c) = self.adm.ce_channel {
            if self.cperms(c) & perm::MANAGE_CHANNELS == 0 {
                self.adm.ce_channel = None;
                if let Some(ui) = self.ui() {
                    ui.global::<AppState>().set_ce_open(false);
                }
            }
        }
        self.refresh_ctx();
    }
}
