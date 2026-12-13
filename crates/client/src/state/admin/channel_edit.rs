//! Editar canal y lo que puedes hacer en el servidor abierto.

use super::*;

impl State {
    // ---------- editar canal ----------

    pub fn open_channel_edit(&mut self, c: Id) {
        let Some(g) = self.guilds.iter().find(|g| g.channels.iter().any(|x| x.id == c)).cloned() else { return };
        let Some(ch) = g.channels.iter().find(|x| x.id == c).cloned() else { return };
        let Some(ui) = self.ui() else { return };
        self.adm.ce_channel = Some(c);
        let private = ch.overwrites.iter().any(|o| o.role_id == 0 && o.deny & perm::VIEW != 0);
        self.adm.ce_roles =
            ch.overwrites.iter().filter(|o| o.role_id != 0 && o.allow & perm::VIEW != 0).map(|o| o.role_id).collect();
        let mut cats: Vec<&proto::Category> = g.categories.iter().collect();
        cats.sort_by_key(|x| (x.position, x.id));
        let mut names: Vec<SharedString> = vec!["Sin categoría".into()];
        names.extend(cats.iter().map(|x| SharedString::from(x.name.as_str())));
        let idx = ch.parent_id.and_then(|p| cats.iter().position(|x| x.id == p)).map_or(0, |i| i + 1);
        ui.global::<AppState>().set_ce_voice(ch.kind == ChannelKind::Voice);
        ui.global::<AppState>().set_ce_name(ch.name.as_str().into());
        ui.global::<AppState>().set_ce_topic(ch.topic.as_str().into());
        ui.global::<AppState>().set_ce_limit(ch.user_limit as f32);
        ui.global::<AppState>().set_ce_cats(ModelRc::new(VecModel::from(names)));
        ui.global::<AppState>().set_ce_cat(idx as i32);
        ui.global::<AppState>().set_ce_private(private);
        let names: Vec<SharedString> = proto::SLOWMODE_STEPS.iter().map(|s| slow_label(*s).into()).collect();
        ui.global::<AppState>().set_ce_slow_names(ModelRc::new(VecModel::from(names)));
        ui.global::<AppState>().set_ce_slow(proto::SLOWMODE_STEPS.iter().position(|s| *s == ch.slowmode).unwrap_or(0) as i32);
        self.refresh_ce_roles();
        ui.global::<AppState>().set_ce_open(true);
    }

    pub(in crate::state) fn refresh_ce_roles(&self) {
        let Some(g) = self.adm.ce_channel.and_then(|c| self.guilds.iter().find(|g| g.channels.iter().any(|x| x.id == c)))
        else {
            return;
        };
        let items: Vec<RoleItem> = g
            .roles
            .iter()
            .map(|r| RoleItem {
                id: r.id as i32,
                name: r.name.as_str().into(),
                color: rgb(r.color),
                has_color: r.color != 0,
                editable: true,
                count: 0,
                on: self.adm.ce_roles.contains(&r.id),
            })
            .collect();
        self.adm.m_ce_roles.set_vec(items);
    }

    pub fn ce_toggle_role(&mut self, id: Id) {
        if !self.adm.ce_roles.remove(&id) {
            self.adm.ce_roles.insert(id);
        }
        self.refresh_ce_roles();
    }

    pub fn ce_save(&mut self) {
        let (Some(c), Some(ui)) = (self.adm.ce_channel, self.ui()) else { return };
        let Some(g) = self.guilds.iter().find(|g| g.channels.iter().any(|x| x.id == c)).cloned() else { return };
        let Some(ch) = g.channels.iter().find(|x| x.id == c).cloned() else { return };
        let voice = ch.kind == ChannelKind::Voice;
        // Lo que maneja esta pantalla: ver (y entrar, en voz). El resto se respeta.
        let bits = if voice { perm::VIEW | perm::CONNECT } else { perm::VIEW };
        let mut ows: Vec<Overwrite> = ch
            .overwrites
            .iter()
            .map(|o| Overwrite { role_id: o.role_id, allow: o.allow & !bits, deny: o.deny & !bits })
            .collect();
        let mut set = |role_id: Id, allow: u64, deny: u64| match ows.iter_mut().find(|o| o.role_id == role_id) {
            Some(o) => {
                o.allow |= allow;
                o.deny |= deny;
            }
            None => ows.push(Overwrite { role_id, allow, deny }),
        };
        if ui.global::<AppState>().get_ce_private() {
            set(0, 0, bits);
            for r in &self.adm.ce_roles {
                set(*r, bits, 0);
            }
        }
        ows.retain(|o| o.allow != 0 || o.deny != 0);
        let mut cats: Vec<&proto::Category> = g.categories.iter().collect();
        cats.sort_by_key(|x| (x.position, x.id));
        let idx = ui.global::<AppState>().get_ce_cat();
        let parent_id = if idx <= 0 { None } else { cats.get(idx as usize - 1).map(|x| x.id) };
        self.send(ClientMsg::ChannelEdit {
            channel_id: c,
            name: ui.global::<AppState>().get_ce_name().to_string(),
            topic: ui.global::<AppState>().get_ce_topic().to_string(),
            user_limit: ui.global::<AppState>().get_ce_limit().round().max(0.0) as u32,
            parent_id,
            overwrites: ows,
            slowmode: proto::SLOWMODE_STEPS.get(ui.global::<AppState>().get_ce_slow().max(0) as usize).copied().unwrap_or(0),
        });
        ui.global::<AppState>().set_ce_open(false);
        self.adm.ce_channel = None;
    }

    // ---------- lo que puedes hacer (para la interfaz) ----------

    pub(in crate::state) fn apply_guild_perms(&self, ui: &AppWindow, g: &Guild) {
        let p = g.perms;
        ui.global::<AppState>().set_can_channels(p & perm::MANAGE_CHANNELS != 0);
        ui.global::<AppState>().set_can_guild(p & perm::MANAGE_GUILD != 0);
        ui.global::<AppState>().set_can_admin(
            p & (perm::MANAGE_ROLES | perm::BAN | perm::KICK | perm::MANAGE_NICKS | perm::TIMEOUT | perm::MANAGE_GUILD | perm::MANAGE_EMOJIS) != 0,
        );
    }

    /// Caja de texto: ¿puedes escribir en el canal abierto?
    pub(in crate::state) fn apply_channel_perms(&self, ui: &AppWindow) {
        let (send, attach, block, topic) = match (self.view, self.cur_channel) {
            (View::Guild(g), Some(c)) => {
                let p = self.cperms(c);
                let topic = self
                    .guild(g)
                    .and_then(|x| x.channels.iter().find(|x| x.id == c))
                    .map(|x| x.topic.clone())
                    .unwrap_or_default();
                let until = self.timed_out_until(g);
                if until > 0 {
                    (false, false, format!("Estás aislado: podrás escribir {}", fmt_time(until)), topic)
                } else if p & perm::SEND == 0 {
                    (false, false, "No tienes permiso para escribir en este canal".into(), topic)
                } else {
                    (true, p & perm::ATTACH != 0, String::new(), topic)
                }
            }
            _ => (true, true, String::new(), String::new()),
        };
        ui.global::<AppState>().set_can_send(send);
        ui.global::<AppState>().set_can_attach(attach);
        ui.global::<AppState>().set_send_block(block.into());
        ui.global::<AppState>().set_chat_topic(topic.into());
        // Modo lento (quien modera no lo tiene)
        let slow = match (self.view, self.cur_channel) {
            (View::Guild(g), Some(c)) if self.cperms(c) & (perm::MANAGE_MESSAGES | perm::MANAGE_CHANNELS) == 0 => {
                self.guild(g).and_then(|x| x.channels.iter().find(|x| x.id == c)).map_or(0, |x| x.slowmode)
            }
            _ => 0,
        };
        let hint = if slow > 0 { format!("Modo lento: un mensaje cada {}", slow_label(slow)) } else { String::new() };
        ui.global::<AppState>().set_slow_hint(hint.into());
    }
}

/// "Desactivado", "10 segundos", "5 minutos", "1 hora"…
pub(in crate::state) fn slow_label(s: u32) -> String {
    match s {
        0 => "Desactivado".into(),
        s if s < 60 => format!("{s} segundos"),
        60 => "1 minuto".into(),
        s if s < 3600 => format!("{} minutos", s / 60),
        3600 => "1 hora".into(),
        s => format!("{} horas", s / 3600),
    }
}
