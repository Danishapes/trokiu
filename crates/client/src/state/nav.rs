//! Navegación entre inicio, servidores, canales y privados.

use super::*;

impl State {
    // ---------- navegación ----------

    pub fn go_home(&mut self) {
        self.view = View::Home;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_view(0);
            ui.global::<AppState>().set_voice_view(false);
        }
        let dm = self.current_dm.filter(|c| self.dms.iter().any(|d| d.channel_id == *c));
        self.open_dm(dm);
        self.refresh_guilds();
    }

    pub fn open_dm(&mut self, channel: Option<Id>) {
        if channel != self.current_dm {
            self.tray_clear();
        }
        self.view = View::Home;
        self.current_dm = channel;
        self.reply_to = None;
        self.editing = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_view(0);
            ui.global::<AppState>().set_voice_view(false);
            ui.global::<AppState>().set_current_dm(channel.map_or(-1, |c| c as i32));
            ui.global::<AppState>().set_reply_active(false);
            ui.global::<AppState>().set_edit_active(false);
        }
        self.reads.hold = None;
        // Abrir un privado cerrado lo vuelve a poner en la lista
        if channel.is_some_and(|c| self.cfg.closed_dms.remove(&c).is_some()) {
            self.save_config();
        }
        if let Some(c) = channel {
            let n = self.unread.get(&c).map(|u| u.count).unwrap_or(0);
            self.mark_new(c, n);
            self.show_new_bar(Some(c), n);
            self.read_now(c);
            self.ensure_history(c);
        }
        self.refresh_header();
        self.dm_panel_load(channel);
        self.refresh_dms();
        self.refresh_friends();
        self.refresh_messages(true);
        self.refresh_typing();
        self.refresh_badges();
    }

    pub fn open_guild(&mut self, id: Id) {
        let Some(g) = self.guild(id) else { return };
        let is_text = |c: Id| g.channels.iter().any(|x| x.id == c && x.kind == ChannelKind::Text);
        let target = self
            .last_channel
            .get(&id)
            .copied()
            .filter(|c| is_text(*c))
            .or_else(|| g.channels.iter().find(|c| c.kind == ChannelKind::Text).map(|c| c.id));
        self.view = View::Guild(id);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_view(1);
            ui.global::<AppState>().set_voice_view(false);
            ui.global::<AppState>().set_current_guild(id as i32);
        }
        if !self.members.contains_key(&id) {
            self.send(ClientMsg::Members { guild_id: id });
        }
        self.refresh_guild_header();
        self.select_channel(target);
        self.refresh_members();
        self.refresh_guilds();
    }

    pub fn select_channel(&mut self, id: Option<Id>) {
        if id != self.cur_channel && !id.is_some_and(|c| matches!(self.channel_name(c), Some((_, ChannelKind::Voice, _)))) {
            self.tray_clear();
        }
        // Un canal de voz no cambia el chat que estás leyendo: te mete a la voz.
        if let Some(cid) = id {
            if matches!(self.channel_name(cid), Some((_, ChannelKind::Voice, _))) {
                self.join_voice(cid);
                return;
            }
        }
        self.cur_channel = id;
        self.reply_to = None;
        self.editing = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_current_channel(id.map_or(-1, |c| c as i32));
            ui.global::<AppState>().set_voice_view(false);
            ui.global::<AppState>().set_reply_active(false);
            ui.global::<AppState>().set_edit_active(false);
        }
        self.reads.hold = None;
        if let (View::Guild(g), Some(c)) = (self.view, id) {
            self.last_channel.insert(g, c);
            let n = self.unread.get(&c).map(|u| u.count).unwrap_or(0);
            self.mark_new(c, n);
            self.show_new_bar(Some(c), n);
            self.read_now(c);
            self.ensure_history(c);
        }
        self.refresh_header();
        self.refresh_sidebar();
        self.refresh_guilds();
        self.refresh_messages(true);
        self.refresh_typing();
    }

    pub(super) fn ensure_history(&mut self, c: Id) {
        if !self.cache.contains_key(&c) {
            self.cache.insert(c, ChanCache { msgs: VecDeque::new(), has_more: false, loading: true });
            self.send(ClientMsg::History { channel_id: c, before: None });
        }
    }

    pub fn load_older(&mut self) {
        let Some(ch) = self.chat_channel() else { return };
        let Some(c) = self.cache.get_mut(&ch) else { return };
        if c.loading || !c.has_more {
            return;
        }
        let Some(first) = c.msgs.front().map(|m| m.id) else { return };
        c.loading = true;
        self.send(ClientMsg::History { channel_id: ch, before: Some(first) });
    }
}
