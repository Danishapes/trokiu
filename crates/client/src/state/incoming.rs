//! Mensajes que llegan: no leídos y avisos.

use super::*;

impl State {
    pub(super) fn on_message(&mut self, m: Message) {
        let Some(ui) = self.ui() else { return };
        self.remember(&m.author);
        let ch = m.channel_id;
        let mine = self.me_id() == Some(m.author.id);
        // Mensaje de un hilo: va a su panel (no a la lista de canales ni a privados)
        if let Some(parent) = self.msgs7.threads.get(&ch).copied() {
            let open = self.msgs7.thread_open == Some(ch) && ui.global::<AppState>().get_side_panel() == 3;
            if !mine && self.mentions_me(&m) && !(open && notify::focused(&ui)) {
                self.alert(&m, parent, false);
            }
            if let Some(c) = self.cache.get_mut(&ch) {
                if !c.msgs.back().is_some_and(|last| last.id >= m.id) {
                    c.msgs.push_back(m);
                }
            }
            if self.msgs7.thread_open == Some(ch) {
                self.refresh_thread_panel();
            }
            return;
        }
        let is_dm = self.guilds.iter().all(|g| g.channels.iter().all(|c| c.id != ch));

        // Privado nuevo o que sube a la cima de la lista
        if is_dm {
            match self.dms.iter().position(|d| d.channel_id == ch) {
                Some(i) => {
                    let mut d = self.dms.remove(i);
                    d.last_message = m.id;
                    self.dms.insert(0, d);
                }
                None if !mine => self.dms.insert(0, Dm { channel_id: ch, user: m.author.clone(), last_message: m.id, group: None }),
                None => {}
            }
        }

        if let Some(list) = self.typing.get_mut(&ch) {
            list.retain(|(n, _)| *n != m.author.username);
            self.refresh_typing();
        }

        let viewing = self.chat_channel() == Some(ch) && !ui.global::<AppState>().get_voice_view();
        let focused = notify::focused(&ui);
        if !mine && !self.is_blocked(m.author.id) {
            let mention = is_dm || self.mentions_me(&m);
            if !viewing || !focused {
                let u = self.unread.entry(ch).or_default();
                u.count += 1;
                if mention {
                    u.mentions += 1;
                }
            }
            // ¿Avisar? Según lo que elegiste para ese servidor o canal
            let level = self.notify_level(ch);
            let wanted = level == 0 || (level == 1 && mention);
            if wanted && (!viewing || !focused) && m.call.is_none() {
                self.alert(&m, ch, is_dm);
            }
            // Lo que te mandan se guarda solo en tu carpeta (hasta 25 MB)
            if let Some(a) = &m.attachment {
                if !self.cfg.no_autosave && a.size <= proto::SMALL_FILE && !a.expired {
                    let (base, id, name) = (self.http.base(), a.id.clone(), a.name.clone());
                    std::thread::spawn(move || {
                        let _ = images::download(&base, &id, &name, |_, _| {});
                    });
                }
            }
            if viewing && focused {
                // Leído al momento si lo estás viendo
                self.read_now(ch);
            }
            self.refresh_guilds();
            self.refresh_badges();
            self.refresh_sidebar();
        } else if is_dm {
            self.refresh_dms();
        }

        let Some(c) = self.cache.get_mut(&ch) else { return };
        if c.msgs.back().is_some_and(|last| last.id >= m.id) {
            return;
        }
        c.msgs.push_back(m);
        if c.msgs.len() > MAX_CACHED {
            c.msgs.pop_front();
            c.has_more = true;
        }
        if self.chat_channel() == Some(ch) {
            let stick = mine || ui.invoke_near_bottom();
            self.refresh_messages(stick);
        }
    }

    /// Pone la línea de "NUEVOS" antes de los últimos `n` mensajes del canal.
    pub(super) fn mark_new(&mut self, channel: Id, n: i32) {
        if n <= 0 {
            self.read_marker.remove(&channel);
            return;
        }
        match self.cache.get(&channel).filter(|c| !c.msgs.is_empty()) {
            Some(c) => {
                let len = c.msgs.len() as i32;
                let marker = if n >= len { 0 } else { c.msgs[(len - n - 1) as usize].id };
                self.read_marker.insert(channel, marker);
            }
            None => {
                self.pending_marker.insert(channel, n);
            }
        }
    }

    /// 0 todos los mensajes · 1 solo menciones · 2 nada
    pub(super) fn notify_level(&self, channel: Id) -> u8 {
        if self.cfg.muted_channels.contains(&channel) {
            return 2;
        }
        match self.channel_name(channel) {
            Some((_, _, Some(g))) => if self.guild_muted(g) { 2 } else { self.cfg.guild_notify.get(&g).copied().unwrap_or(0) },
            _ => 0,
        }
    }

    /// Sonido, notificación de Windows y parpadeo de la barra de tareas.
    pub(super) fn alert(&self, m: &Message, channel: Id, is_dm: bool) {
        if self.my_status == Status::Dnd {
            return;
        }
        let Some(ui) = self.ui() else { return };
        if !self.cfg.no_sounds {
            notify::ding();
        }
        if notify::focused(&ui) {
            return;
        }
        notify::flash(&ui);
        if self.cfg.no_toasts || self.streamer_quiet() {
            return;
        }
        let author = self.users.get(&m.author.id).map(|u| u.username.clone()).unwrap_or_else(|| m.author.username.clone());
        let title = match self.channel_name(channel) {
            Some((name, _, Some(g))) if !is_dm => {
                let gname = self.guild(g).map(|g| g.name.clone()).unwrap_or_default();
                format!("{author} (#{name}, {gname})")
            }
            _ => author,
        };
        let mut text: String = proto::hide_spoilers(&m.content).chars().take(140).collect();
        if text.is_empty() {
            text = m.attachment.as_ref().map(|a| format!("Envió {}", a.name)).unwrap_or_default();
        }
        let weak = self.ui.clone();
        winsys::toast(&title, &text, move || {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    use slint::winit_030::WinitWindowAccessor;
                    let _ = ui.show();
                    ui.window().with_winit_window(|w| {
                        w.set_minimized(false);
                        w.focus_window();
                    });
                }
                with(|s| s.open_any(channel));
            });
        });
    }

    /// Abre un canal o privado cualquiera (desde una notificación o un resultado).
    pub fn open_any(&mut self, channel: Id) {
        match self.channel_name(channel) {
            Some((_, ChannelKind::Dm, _)) => self.open_dm(Some(channel)),
            Some((_, ChannelKind::Text, Some(g))) => {
                if self.view != View::Guild(g) {
                    self.open_guild(g);
                }
                self.select_channel(Some(channel));
            }
            _ => {}
        }
    }
}
