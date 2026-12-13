//! Pintar mensajes y quién está escribiendo.

use super::*;

impl State {
    pub(super) fn msg_item(&self, m: &Message, prev: Option<&Message>) -> MsgItem {
        let me = self.me_id();
        let new_day = prev.is_none_or(|p| day_of(p.created_at) != day_of(m.created_at));
        let marker = self.chat_channel().and_then(|c| self.read_marker.get(&c)).copied();
        let new_line = me != Some(m.author.id)
            && marker.is_some_and(|r| m.id > r && prev.is_none_or(|p| p.id <= r));
        // Un aviso de llamada corta el grupo: lo que venga después lleva nombre y foto
        let grouped = m.reply.is_none()
            && m.call.is_none()
            && !new_day
            && !new_line
            && prev.is_some_and(|p| p.call.is_none() && p.author.id == m.author.id && m.created_at - p.created_at < 5 * 60 * 1000);
        let gid = match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        };
        let display = self.display_name(gid, m.author.id, &m.author.username);
        let name = display.as_str();
        let role_color = gid.and_then(|g| self.role_color(g, m.author.id));
        // Permisos en el canal del mensaje (en privados, los de siempre)
        let cp = if gid.is_some() { self.cperms(m.channel_id) } else { 0 };
        let manage = cp & proto::perm::MANAGE_MESSAGES != 0;
        let (blocks, jumbo) = self.rich_parts(m);
        // Foto distinta en este servidor (si la puso)
        let (avatar, has_avatar) = gid.and_then(|g| self.guild_avatar(g, m.author.id)).unwrap_or_else(|| self.avatar_of(m.author.id));
        let mut content = m.content.clone();
        if m.edited {
            content.push_str("  (editado)");
        }
        let (mut kind, mut img, mut loaded, mut w, mut h, mut aname, mut asize, mut note, mut expired) =
            (0, Image::default(), false, 0.0, 0.0, String::new(), String::new(), String::new(), false);
        if let Some(a) = &m.attachment {
            aname = a.name.clone();
            asize = images::human_size(a.size);
            let local = images::local_path(&a.id, &a.name).is_some_and(|p| p.exists());
            expired = a.expired && !local;
            note = if local {
                "guardado en tu PC".into()
            } else if a.expired {
                "ya no está en el servidor".into()
            } else if a.expires_at > 0 {
                expiry_note(a.expires_at)
            } else {
                String::new()
            };
            if a.kind == AttachKind::Image {
                kind = 1;
                (w, h) = thumb_size(a.width, a.height);
                if !expired {
                    if let Some(i) = self.image(&a.id, &a.name, Kind::Thumb) {
                        img = i;
                        loaded = true;
                    }
                }
            } else if crate::voice_note::playable(&a.name) && !expired {
                kind = 3;
            } else {
                kind = 2;
            }
        }
        let (mut emb_img, mut emb_has_img, mut ew, mut eh) = (Image::default(), false, 0.0, 0.0);
        if let Some(e) = &m.embed {
            if let Some(id) = &e.image {
                (ew, eh) = thumb_size(e.image_w, e.image_h);
                if let Some(i) = self.image(id, "", Kind::Thumb) {
                    emb_img = i;
                    emb_has_img = true;
                }
            }
        }
        let reactions: Vec<ReactionItem> = m
            .reactions
            .iter()
            .map(|r| {
                // Súper reacción: la clave lleva "!" delante
                let (key, big) = proto::split_super(&r.emoji);
                ReactionItem {
                    emoji: r.emoji.as_str().into(),
                    count: r.users.len() as i32,
                    mine: me.is_some_and(|me| r.users.contains(&me)),
                    image: self.emoji_image(key),
                    big,
                }
            })
            .collect();
        let mut it = MsgItem {
            id: m.id as i32,
            author: name.into(),
            initial: initial(name).into(),
            color: color_for(name),
            avatar,
            has_avatar,
            content: content.into(),
            time: fmt_time(m.created_at).into(),
            grouped,
            can_edit: me == Some(m.author.id),
            can_delete: me == Some(m.author.id) || manage,
            mention: me != Some(m.author.id) && self.mentions_me(m),
            has_reply: m.reply.is_some(),
            reply_id: m.reply.as_ref().map(|r| r.id as i32).unwrap_or(-1),
            reply_author: m.reply.as_ref().map(|r| r.author.clone()).unwrap_or_default().into(),
            reply_text: m.reply.as_ref().map(|r| proto::hide_spoilers(&r.snippet)).unwrap_or_default().into(),
            attach_kind: kind,
            attach_image: img,
            attach_loaded: loaded,
            attach_w: w,
            attach_h: h,
            attach_spoiler: aname.starts_with(proto::SPOILER_PREFIX),
            attach_name: aname.strip_prefix(proto::SPOILER_PREFIX).unwrap_or(&aname).into(),
            attach_size: asize.into(),
            attach_note: note.into(),
            attach_expired: expired,
            attach_dur: m.attachment.as_ref().and_then(|a| crate::voice_note::note_seconds(&a.name)).map(crate::voice_note::clock).unwrap_or_default().into(),
            attach_voice: m.attachment.as_ref().is_some_and(|a| crate::voice_note::note_seconds(&a.name).is_some()),
            reactions: ModelRc::new(VecModel::from(reactions)),
            day_label: if new_day { day_label(m.created_at).into() } else { SharedString::new() },
            new_line,
            pinned: m.pinned,
            can_pin: me == Some(m.author.id) || manage || self.view == View::Home,
            has_embed: m.embed.is_some(),
            embed_url: m.embed.as_ref().map(|e| e.url.clone()).unwrap_or_default().into(),
            embed_site: m.embed.as_ref().map(|e| e.site.clone()).unwrap_or_default().into(),
            embed_title: m.embed.as_ref().map(|e| e.title.clone()).unwrap_or_default().into(),
            embed_desc: m.embed.as_ref().map(|e| e.description.clone()).unwrap_or_default().into(),
            embed_image: emb_img,
            embed_has_image: emb_has_img,
            embed_w: ew,
            embed_h: eh,
            place: SharedString::new(),
            link_url: proto::first_url(&m.content).unwrap_or("").into(),
            name_color: role_color.unwrap_or_else(|| color_for(name)),
            blocks: ModelRc::new(VecModel::from(blocks)),
            more: ModelRc::new(VecModel::from(self.more_items(m))),
            jumbo: ModelRc::new(VecModel::from(jumbo)),
            has_thread: m.thread.is_some(),
            thread_name: m.thread.as_ref().map(|t| t.name.clone()).unwrap_or_default().into(),
            thread_info: m
                .thread
                .as_ref()
                .map(|t| match t.count {
                    0 => "Abrir hilo".to_string(),
                    1 => format!("1 mensaje · {}", fmt_time(t.last_at)),
                    n => format!("{n} mensajes · {}", fmt_time(t.last_at)),
                })
                .unwrap_or_default()
                .into(),
            fwd_text: m.forwarded.as_ref().map(|f| format!("Reenviado · de {} en {}", f.author, f.place)).unwrap_or_default().into(),
            call: false,
            call_text: SharedString::new(),
            call_missed: false,
            call_live: false,
            has_quote: false,
            quote_url: SharedString::new(),
            quote_author: SharedString::new(),
            quote_text: SharedString::new(),
        };
        if let Some((url, author, text)) = self.quote_of(&m.content) {
            it.has_quote = true;
            it.quote_url = url.into();
            it.quote_author = author.into();
            it.quote_text = text.into();
        }
        // Aviso de llamada (no es un mensaje de texto)
        if let Some(c) = &m.call {
            self.fill_call_note(&mut it, m, c);
        }
        // De alguien que bloqueaste: se esconde
        if self.is_blocked(m.author.id) {
            let hidden = TextBlock {
                kind: 0,
                runs: ModelRc::default(),
                plain: "Mensaje de una persona que bloqueaste".into(),
                simple: true,
            };
            it.blocks = ModelRc::new(VecModel::from(vec![hidden]));
            it.jumbo = ModelRc::default();
            it.more = ModelRc::default();
            it.attach_kind = 0;
            it.has_embed = false;
            it.has_avatar = false;
            it.content = SharedString::new();
        }
        it
    }

    /// Mensajes compactos (fijados y búsqueda), con el canal donde están.
    pub(super) fn mini_items(&mut self, messages: &[Message]) -> Vec<MsgItem> {
        messages
            .iter()
            .map(|m| {
                self.jump_index.insert(m.id, m.channel_id);
                let mut it = self.msg_item(m, None);
                it.day_label = SharedString::new();
                it.new_line = false;
                it.time = fmt_time(m.created_at).into();
                it.content = proto::hide_spoilers(&it.content).into();
                it.place = match self.channel_name(m.channel_id) {
                    Some((n, ChannelKind::Text, _)) => format!("#{n}").into(),
                    _ => SharedString::new(),
                };
                it
            })
            .collect()
    }

    pub(super) fn refresh_messages(&self, scroll: bool) {
        let cache = self.chat_channel().and_then(|c| self.cache.get(&c));
        let items: Vec<MsgItem> = match cache {
            Some(c) => {
                let mut prev: Option<&Message> = None;
                c.msgs
                    .iter()
                    .map(|m| {
                        let it = self.msg_item(m, prev);
                        prev = Some(m);
                        it
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        self.m_msgs.set_vec(items);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_has_more(cache.is_some_and(|c| c.has_more));
            // Todavía no llegó nada: se ven renglones de carga
            let waiting = self.chat_channel().is_some() && cache.is_none_or(|c| c.msgs.is_empty() && c.loading);
            ui.global::<AppState>().set_history_loading(waiting);
        }
        if scroll {
            self.scroll_bottom();
        }
    }

    pub(super) fn refresh_typing(&self) {
        let Some(ui) = self.ui() else { return };
        let names: Vec<&str> = self
            .chat_channel()
            .and_then(|c| self.typing.get(&c))
            .map(|l| l.iter().filter(|(_, t)| t.elapsed() < TYPING_SHOW_FOR).map(|(n, _)| n.as_str()).collect())
            .unwrap_or_default();
        ui.global::<AppState>().set_typing_text(typing_text(&names).into());
    }

    pub(super) fn start_typing_timer(&self) {
        if self.typing_timer.running() {
            return;
        }
        self.typing_timer.start(TimerMode::Repeated, Duration::from_secs(1), || {
            with(|s| {
                for list in s.typing.values_mut() {
                    list.retain(|(_, t)| t.elapsed() < TYPING_SHOW_FOR);
                }
                s.typing.retain(|_, l| !l.is_empty());
                s.refresh_typing();
                if s.typing.is_empty() {
                    s.typing_timer.stop();
                }
            });
        });
    }
}
