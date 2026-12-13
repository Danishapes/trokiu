//! v0.7: mensajes con formato, emojis (incluidos y del servidor), sugerencias
//! al escribir @ # :, varios archivos, hilos, reenviar y bandeja de menciones.

use trokiu_proto::{Emoji, ThreadInfo, perm};

use super::*;
use crate::{AttachItem, EmojiItem, FwdItem, RunItem, SuggestItem, TextBlock, emoji, markdown};

#[derive(Clone, Copy, PartialEq)]
enum EmojiTarget {
    Composer,
    React(Id),
}

pub(super) struct Msgs {
    /// Hilo → canal donde está.
    pub threads: HashMap<Id, Id>,
    pub thread_open: Option<Id>,
    emoji_target: Option<EmojiTarget>,
    /// Lo que se inserta con cada sugerencia.
    suggest: Vec<String>,
    fwd_msg: Option<Id>,
    /// (canal, nombre, detalle, es privado)
    fwd_all: Vec<(Id, String, String, bool)>,
    fwd_shown: Vec<Id>,
    m_emoji: Rc<VecModel<EmojiItem>>,
    m_suggest: Rc<VecModel<SuggestItem>>,
    m_thread: Rc<VecModel<MsgItem>>,
    m_inbox: Rc<VecModel<MsgItem>>,
    m_fwd: Rc<VecModel<FwdItem>>,
    m_gs_emojis: Rc<VecModel<EmojiItem>>,
}

impl Msgs {
    pub fn new() -> Self {
        Self {
            threads: HashMap::new(),
            thread_open: None,
            emoji_target: None,
            suggest: Vec::new(),
            fwd_msg: None,
            fwd_all: Vec::new(),
            fwd_shown: Vec::new(),
            m_emoji: model(),
            m_suggest: model(),
            m_thread: model(),
            m_inbox: model(),
            m_fwd: model(),
            m_gs_emojis: model(),
        }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<AppState>().set_emoji_items(ModelRc::from(self.m_emoji.clone()));
        ui.global::<AppState>().set_suggest_items(ModelRc::from(self.m_suggest.clone()));
        ui.global::<AppState>().set_thread_msgs(ModelRc::from(self.m_thread.clone()));
        ui.global::<AppState>().set_inbox_msgs(ModelRc::from(self.m_inbox.clone()));
        ui.global::<AppState>().set_fwd_items(ModelRc::from(self.m_fwd.clone()));
        ui.global::<AppState>().set_gs_emojis(ModelRc::from(self.m_gs_emojis.clone()));
    }
}

impl State {
    // ---------- emojis ----------

    fn custom_by_name(&self, gid: Option<Id>, name: &str) -> Option<&Emoji> {
        self.guild(gid?)?.emojis.iter().find(|e| e.name == name)
    }

    /// Imagen de un emoji: incluido ("fire") o del servidor ("c:12").
    pub(super) fn emoji_image(&self, key: &str) -> Image {
        if let Some(id) = key.strip_prefix("c:").and_then(|i| i.parse::<Id>().ok()) {
            // De mis servidores o de otro (se pide al servidor si no lo conozco)
            let file = self.emoji_any(id).map(|e| e.file.clone());
            return file.and_then(|f| self.image(&f, "", Kind::Avatar)).unwrap_or_default();
        }
        emoji::image(key).unwrap_or_default()
    }

    fn cur_guild_id(&self) -> Option<Id> {
        match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        }
    }

    // ---------- texto con formato ----------

    /// Nombres que se resaltan como mención en el servidor abierto.
    fn mention_names(&self, gid: Option<Id>) -> Vec<String> {
        let mut v = vec!["everyone".to_string(), "here".to_string()];
        match gid {
            Some(g) => {
                for m in self.members.get(&g).into_iter().flatten() {
                    v.push(m.user.username.clone());
                }
                if let Some(guild) = self.guild(g) {
                    v.extend(guild.roles.iter().map(|r| r.name.clone()));
                }
            }
            None => {
                if let Some(me) = &self.me {
                    v.push(me.username.clone());
                }
                v.extend(self.dms.iter().map(|d| d.user.username.clone()));
            }
        }
        v
    }

    /// Bloques con formato y, si el mensaje es solo emojis, sus imágenes en grande.
    pub(super) fn rich_parts(&self, m: &Message) -> (Vec<TextBlock>, Vec<Image>) {
        let gid = self.cur_guild_id();
        let custom = |n: &str| self.custom_by_name(gid, n).map(|e| format!("c:{}", e.id));
        if !m.edited {
            if let Some(keys) = markdown::only_emojis(&m.content, custom) {
                return (Vec::new(), keys.iter().map(|k| self.emoji_image(k)).collect());
            }
        }
        let names = self.mention_names(gid);
        let channels: Vec<(String, i64)> = gid
            .and_then(|g| self.guild(g))
            .map(|g| g.channels.iter().filter(|c| c.kind == ChannelKind::Text).map(|c| (c.name.to_lowercase(), c.id)).collect())
            .unwrap_or_default();
        let ctx = markdown::Ctx { mentions: &names, custom: &custom, channels: &channels };
        let mut blocks = markdown::blocks(&m.content, &ctx);
        if m.edited {
            let faint = markdown::Run { text: " (editado)".into(), ..Default::default() };
            match blocks.last_mut() {
                Some(b) if b.kind != 1 && b.kind != 5 => {
                    if b.simple {
                        b.plain.push_str("  (editado)");
                    } else {
                        b.runs.push(faint);
                        if let Some(last) = b.runs.last_mut() {
                            last.underline = false;
                        }
                    }
                }
                _ => blocks.push(markdown::Block { kind: 0, runs: Vec::new(), plain: "(editado)".into(), simple: true }),
            }
        }
        let edited_marker = m.edited;
        let out = blocks
            .into_iter()
            .map(|b| {
                let n = b.runs.len();
                let runs: Vec<RunItem> = b
                    .runs
                    .into_iter()
                    .enumerate()
                    .map(|(i, r)| RunItem {
                        faint: edited_marker && i + 1 == n && r.text == " (editado)",
                        is_emoji: r.emoji.is_some(),
                        emoji: r.emoji.as_deref().map(|k| self.emoji_image(k)).unwrap_or_default(),
                        text: r.text.into(),
                        bold: r.bold,
                        italic: r.italic,
                        underline: r.underline,
                        strike: r.strike,
                        code: r.code,
                        spoiler: r.spoiler,
                        mention: r.mention,
                        link: r.link.into(),
                        space: r.space,
                        mark: false,
                    })
                    .collect();
                TextBlock { kind: b.kind, runs: ModelRc::new(VecModel::from(runs)), plain: b.plain.into(), simple: b.simple }
            })
            .collect();
        (out, Vec::new())
    }

    /// Archivos del mensaje después del primero.
    pub(super) fn more_items(&self, m: &Message) -> Vec<AttachItem> {
        m.attachments
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, a)| {
                let local = images::local_path(&a.id, &a.name).is_some_and(|p| p.exists());
                let expired = a.expired && !local;
                let note = if local {
                    "guardado en tu PC".to_string()
                } else if a.expired {
                    "ya no está en el servidor".into()
                } else {
                    String::new()
                };
                let (kind, mut img, mut loaded, mut w, mut h) = (if a.kind == AttachKind::Image { 1 } else { 2 }, Image::default(), false, 0.0, 0.0);
                if kind == 1 {
                    (w, h) = thumb_size(a.width, a.height);
                    if !expired {
                        if let Some(x) = self.image(&a.id, &a.name, Kind::Thumb) {
                            img = x;
                            loaded = true;
                        }
                    }
                }
                AttachItem {
                    index: i as i32,
                    kind,
                    image: img,
                    loaded,
                    w,
                    h,
                    name: a.name.strip_prefix(proto::SPOILER_PREFIX).unwrap_or(&a.name).into(),
                    size: images::human_size(a.size).into(),
                    note: note.into(),
                    expired,
                    spoiler: a.name.starts_with(proto::SPOILER_PREFIX),
                }
            })
            .collect()
    }

    /// ¿Este mensaje me menciona? (por nombre, @everyone/@here o uno de mis roles)
    pub(super) fn mentions_me(&self, m: &Message) -> bool {
        let Some(me) = &self.me else { return false };
        if proto::mentions(&m.content, &me.username) || (m.mention_all && self.everyone_counts(m.channel_id)) {
            return true;
        }
        if m.mention_roles.is_empty() || !self.role_mentions_count(m.channel_id) {
            return false;
        }
        self.members
            .values()
            .flatten()
            .filter(|x| x.user.id == me.id)
            .any(|x| x.roles.iter().any(|r| m.mention_roles.contains(r)))
    }

    pub fn open_attachment_at(&mut self, message_id: Id, idx: usize) {
        let Some(att) = self.find_msg(message_id).and_then(|m| {
            m.attachments.get(idx).cloned().or_else(|| if idx == 0 { m.attachment.clone() } else { None })
        }) else {
            return;
        };
        let local = images::local_path(&att.id, &att.name).filter(|p| p.exists());
        if att.expired && local.is_none() {
            return self.toast("Ese archivo ya caducó en el servidor y no lo tienes guardado".into());
        }
        if att.kind == AttachKind::Image {
            self.viewer = Some((att.id.clone(), att.name.clone()));
            if let Some(ui) = self.ui() {
                let img = self
                    .image(&att.id, &att.name, Kind::Full)
                    .or_else(|| self.image(&att.id, &att.name, Kind::Thumb))
                    .unwrap_or_default();
                ui.global::<AppState>().set_viewer_image(img);
                ui.global::<AppState>().set_viewer_name(att.name.as_str().into());
                ui.global::<AppState>().set_viewer_open(true);
            }
        } else {
            self.download_then(att.id, att.name, true);
        }
    }

    // ---------- selector de emojis ----------

    pub fn open_emoji_composer(&mut self) {
        self.open_emoji(EmojiTarget::Composer);
    }

    pub fn more_reactions(&mut self, message_id: Id) {
        self.open_emoji(EmojiTarget::React(message_id));
    }

    fn open_emoji(&mut self, target: EmojiTarget) {
        let Some(ui) = self.ui() else { return };
        if ui.global::<AppState>().get_emoji_open() && self.msgs7.emoji_target == Some(target) {
            ui.global::<AppState>().set_emoji_open(false);
            return;
        }
        self.msgs7.emoji_target = Some(target);
        // Súper reacción: solo al reaccionar, y empieza apagada
        ui.global::<crate::Prefs>().set_picker_react(matches!(target, EmojiTarget::React(_)));
        ui.global::<crate::Prefs>().set_super_react(false);
        ui.global::<AppState>().set_emoji_query("".into());
        self.refresh_emoji_items("");
        self.refresh_recent_emojis();
        ui.global::<AppState>().set_emoji_open(true);
    }

    fn refresh_emoji_items(&self, q: &str) {
        let ql = q.trim().trim_matches(':').to_lowercase();
        let mut items: Vec<EmojiItem> = Vec::new();
        // Primero los del servidor abierto y después los de todos mis servidores
        // (sirven en cualquier chat)
        for g in self.guilds_current_first() {
            for e in g.emojis.iter().filter(|e| ql.is_empty() || e.name.contains(&ql)) {
                let key = format!("c:{}", e.id);
                items.push(EmojiItem { image: self.emoji_image(&key), key: key.into(), name: e.name.as_str().into(), id: e.id as i32 });
            }
        }
        for n in emoji::search(&ql) {
            items.push(EmojiItem { key: n.into(), name: n.into(), image: self.emoji_image(n), id: 0 });
        }
        self.msgs7.m_emoji.set_vec(items);
    }

    pub fn emoji_search(&mut self, q: &str) {
        self.refresh_emoji_items(q);
    }

    pub fn emoji_pick(&mut self, key: &str) {
        let Some(ui) = self.ui() else { return };
        self.note_emoji(key);
        match self.msgs7.emoji_target {
            Some(EmojiTarget::React(mid)) => {
                ui.global::<AppState>().set_emoji_open(false);
                if ui.global::<crate::Prefs>().get_super_react() {
                    self.react(mid, &proto::super_key(key));
                } else {
                    self.react(mid, key);
                }
            }
            _ => {
                let name = match key.strip_prefix("c:").and_then(|i| i.parse::<Id>().ok()) {
                    Some(id) => self.emoji_any(id).map(|e| e.name.clone()).unwrap_or_default(),
                    None => key.to_owned(),
                };
                let mut d = ui.global::<AppState>().get_draft().to_string();
                if !d.is_empty() && !d.ends_with(' ') {
                    d.push(' ');
                }
                d.push_str(&format!(":{name}: "));
                ui.global::<AppState>().set_draft(d.into());
                ui.global::<AppState>().set_emoji_open(false);
                ui.invoke_focus_composer();
            }
        }
    }

    // ---------- sugerencias al escribir ----------

    pub fn draft_changed(&mut self, text: &str) {
        let token = text.rsplit(char::is_whitespace).next().unwrap_or("");
        let mut items: Vec<SuggestItem> = Vec::new();
        let mut inserts: Vec<String> = Vec::new();
        let gid = self.cur_guild_id();
        let text_color = Color::from_rgb_u8(0xe8, 0xea, 0xed);
        if let Some(q) = token.strip_prefix('@') {
            let ql = q.to_lowercase();
            if let Some(g) = gid {
                let can_all = self.cur_channel.is_some_and(|c| self.cperms(c) & perm::MENTION_EVERYONE != 0);
                if can_all {
                    for (n, d) in [("everyone", "Avisa a todos los del canal"), ("here", "Avisa a los que están conectados")] {
                        if n.starts_with(&ql) {
                            items.push(SuggestItem { label: format!("@{n}").into(), detail: d.into(), tint: text_color, ..Default::default() });
                            inserts.push(format!("@{n}"));
                        }
                    }
                }
                let mut people: Vec<&Member> = self
                    .members
                    .get(&g)
                    .into_iter()
                    .flatten()
                    .filter(|m| {
                        m.user.username.to_lowercase().starts_with(&ql)
                            || m.nick.as_ref().is_some_and(|n| n.to_lowercase().starts_with(&ql))
                    })
                    .collect();
                people.sort_by_key(|m| (self.user_status(m.user.id) == Status::Offline, m.user.username.to_lowercase()));
                for m in people.into_iter().take(8) {
                    let (img, has) = self.avatar_of(m.user.id);
                    let label = self.display_name(Some(g), m.user.id, &m.user.username);
                    items.push(SuggestItem {
                        label: label.into(),
                        detail: format!("@{}", m.user.username).into(),
                        image: img,
                        has_image: has,
                        tint: self.role_color(g, m.user.id).unwrap_or(text_color),
                    });
                    inserts.push(format!("@{}", m.user.username));
                }
                if let Some(guild) = self.guild(g) {
                    for r in guild.roles.iter().filter(|r| r.name.to_lowercase().starts_with(&ql)).take(4) {
                        let tint = if r.color != 0 {
                            Color::from_rgb_u8((r.color >> 16) as u8, (r.color >> 8) as u8, r.color as u8)
                        } else {
                            text_color
                        };
                        items.push(SuggestItem { label: format!("@{}", r.name).into(), detail: "rol".into(), tint, ..Default::default() });
                        inserts.push(format!("@{}", r.name));
                    }
                }
            } else if let Some(d) = self.current_dm.and_then(|c| self.dms.iter().find(|d| d.channel_id == c)) {
                if d.user.username.to_lowercase().starts_with(&ql) {
                    let (img, has) = self.avatar_of(d.user.id);
                    items.push(SuggestItem { label: d.user.username.as_str().into(), detail: "".into(), image: img, has_image: has, tint: text_color });
                    inserts.push(format!("@{}", d.user.username));
                }
            }
        } else if let Some(q) = token.strip_prefix('#') {
            let ql = q.to_lowercase();
            if let Some(g) = gid.and_then(|g| self.guild(g)) {
                for c in g.channels.iter().filter(|c| c.kind == ChannelKind::Text && c.name.starts_with(&ql)).take(8) {
                    items.push(SuggestItem { label: format!("#{}", c.name).into(), detail: "canal".into(), tint: text_color, ..Default::default() });
                    inserts.push(format!("#{}", c.name));
                }
            }
        } else if let Some(q) = token.strip_prefix(':').filter(|q| q.len() >= 2 && !q.contains(':')) {
            let ql = q.to_lowercase();
            let guilds = self.guilds_current_first();
            for g in guilds {
                let here = Some(g.id) == gid;
                for e in g.emojis.iter().filter(|e| e.name.contains(&ql)).take(4) {
                    if items.len() >= 4 {
                        break;
                    }
                    let key = format!("c:{}", e.id);
                    let detail = if here { "del servidor".to_string() } else { g.name.clone() };
                    items.push(SuggestItem { label: format!(":{}:", e.name).into(), detail: detail.into(), image: self.emoji_image(&key), has_image: true, tint: text_color });
                    inserts.push(format!(":{}:", e.name));
                }
            }
            for n in emoji::search(&ql).into_iter().take(8 - items.len().min(8)) {
                items.push(SuggestItem { label: format!(":{n}:").into(), detail: "".into(), image: self.emoji_image(n), has_image: true, tint: text_color });
                inserts.push(format!(":{n}:"));
            }
        }
        // Si ya escribió exactamente la sugerencia, no molestar
        if inserts.len() == 1 && inserts[0].eq_ignore_ascii_case(token) {
            items.clear();
            inserts.clear();
        }
        self.msgs7.suggest = inserts;
        self.msgs7.m_suggest.set_vec(items);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_suggest_sel(0);
        }
    }

    pub fn suggest_pick(&mut self, i: i32) {
        let Some(ins) = self.msgs7.suggest.get(i as usize).cloned() else { return };
        // :emoji: elegido de la lista: cuenta como usado
        if let Some(name) = ins.strip_prefix(':').and_then(|s| s.strip_suffix(':')) {
            let key = if proto::emoji_index(name).is_some() {
                Some(name.to_owned())
            } else {
                self.custom_by_name(self.cur_guild_id(), name).map(|e| format!("c:{}", e.id))
            };
            if let Some(k) = key {
                self.note_emoji(&k);
            }
        }
        let Some(ui) = self.ui() else { return };
        let d = ui.global::<AppState>().get_draft().to_string();
        let cut = d.rfind(char::is_whitespace).map_or(0, |p| p + 1);
        let new = format!("{}{} ", &d[..cut], ins);
        ui.global::<AppState>().set_draft(new.into());
        self.msgs7.suggest.clear();
        self.msgs7.m_suggest.set_vec(Vec::new());
        ui.invoke_focus_composer();
    }

    pub(super) fn clear_suggestions(&mut self) {
        self.msgs7.suggest.clear();
        self.msgs7.m_suggest.set_vec(Vec::new());
    }

    // ---------- hilos ----------

    /// Anota los hilos que vienen en los mensajes (para reconocer sus mensajes).
    pub(super) fn note_threads(&mut self, msgs: &[Message]) {
        for m in msgs {
            if let Some(t) = &m.thread {
                self.msgs7.threads.insert(t.id, m.channel_id);
            }
        }
    }

    pub fn open_thread(&mut self, message_id: Id) {
        let Some(m) = self.find_msg(message_id).cloned() else { return };
        match &m.thread {
            Some(t) => self.show_thread(m.channel_id, t.clone()),
            None => {
                // Nombre sugerido: el texto del mensaje sin los :emojis:
                let clean: Vec<&str> = m.content.split_whitespace().filter(|w| !(w.len() > 2 && w.starts_with(':') && w.ends_with(':'))).collect();
                let suggested: String = clean.join(" ").chars().take(40).collect();
                self.ask(
                    super::admin::Prompt::ThreadName(message_id),
                    "Crear hilo",
                    "Una conversación aparte sobre este mensaje, sin llenar el canal.",
                    suggested.trim(),
                    "Nombre del hilo",
                    "Crear hilo",
                    false,
                );
            }
        }
    }

    pub(super) fn show_thread(&mut self, parent: Id, t: ThreadInfo) {
        self.msgs7.threads.insert(t.id, parent);
        self.msgs7.thread_open = Some(t.id);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_thread_title(t.name.as_str().into());
            ui.global::<AppState>().set_thread_draft("".into());
            ui.global::<AppState>().set_side_panel(3);
        }
        self.ensure_history(t.id);
        self.refresh_thread_panel();
    }

    pub(super) fn refresh_thread_panel(&mut self) {
        let Some(t) = self.msgs7.thread_open else { return };
        let msgs: Vec<Message> = self.cache.get(&t).map(|c| c.msgs.iter().cloned().collect()).unwrap_or_default();
        let mut items = self.mini_items(&msgs);
        for it in &mut items {
            it.place = SharedString::new();
        }
        self.msgs7.m_thread.set_vec(items);
    }

    pub fn thread_send(&mut self, text: &str) {
        let Some(t) = self.msgs7.thread_open else { return };
        match proto::clean_message(text) {
            Ok(content) => {
                self.send(ClientMsg::Send { channel_id: t, content, reply_to: None, attachment: None, attachments: Vec::new() });
                if let Some(ui) = self.ui() {
                    ui.global::<AppState>().set_thread_draft("".into());
                }
            }
            Err(e) => self.toast(e.into()),
        }
    }

    // ---------- bandeja de menciones ----------

    pub fn open_inbox(&mut self) {
        if let Some(ui) = self.ui() {
            if ui.global::<AppState>().get_side_panel() == 4 {
                ui.global::<AppState>().set_side_panel(0);
                return;
            }
            ui.global::<AppState>().set_side_panel(4);
        }
        self.msgs7.m_inbox.set_vec(Vec::new());
        self.send(ClientMsg::Inbox);
    }

    pub(super) fn on_inbox(&mut self, msgs: Vec<Message>) {
        let items = self.mini_items(&msgs);
        self.msgs7.m_inbox.set_vec(items);
    }

    // ---------- reenviar ----------

    pub fn open_forward(&mut self, message_id: Id) {
        let Some(ui) = self.ui() else { return };
        self.msgs7.fwd_msg = Some(message_id);
        let mut all = Vec::new();
        for g in &self.guilds {
            for c in g.channels.iter().filter(|c| c.kind == ChannelKind::Text && c.perms & perm::SEND != 0) {
                all.push((c.id, format!("#{}", c.name), g.name.clone(), false));
            }
        }
        for d in &self.dms {
            all.push((d.channel_id, d.user.username.clone(), "mensaje privado".into(), true));
        }
        self.msgs7.fwd_all = all;
        ui.global::<AppState>().set_fwd_query("".into());
        self.fwd_search("");
        ui.global::<AppState>().set_fwd_open(true);
    }

    pub fn fwd_search(&mut self, q: &str) {
        let ql = q.trim().trim_start_matches(['#', '@']).to_lowercase();
        let shown: Vec<&(Id, String, String, bool)> = self
            .msgs7
            .fwd_all
            .iter()
            .filter(|(_, n, d, _)| ql.is_empty() || n.to_lowercase().contains(&ql) || d.to_lowercase().contains(&ql))
            .take(60)
            .collect();
        self.msgs7.fwd_shown = shown.iter().map(|x| x.0).collect();
        let items: Vec<FwdItem> = shown
            .iter()
            .map(|(id, n, d, dm)| FwdItem { id: *id as i32, label: n.as_str().into(), detail: d.as_str().into(), dm: *dm })
            .collect();
        self.msgs7.m_fwd.set_vec(items);
    }

    pub fn fwd_pick(&mut self, i: i32) {
        let (Some(mid), Some(to)) = (self.msgs7.fwd_msg, self.msgs7.fwd_shown.get(i as usize).copied()) else { return };
        self.send(ClientMsg::Forward { message_id: mid, channel_id: to });
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_fwd_open(false);
        }
        let name = self.msgs7.fwd_all.iter().find(|x| x.0 == to).map(|x| x.1.clone()).unwrap_or_default();
        self.toast(format!("Reenviado a {name}"));
    }

    // ---------- emojis del servidor (ajustes) ----------

    pub(super) fn refresh_gs_emojis(&self, gid: Option<Id>) {
        let items: Vec<EmojiItem> = gid
            .and_then(|g| self.guild(g))
            .map(|g| {
                g.emojis
                    .iter()
                    .map(|e| {
                        let key = format!("c:{}", e.id);
                        EmojiItem { image: self.emoji_image(&key), key: key.into(), name: e.name.as_str().into(), id: e.id as i32 }
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.msgs7.m_gs_emojis.set_vec(items);
    }

    pub fn gs_emoji_upload(&mut self) {
        let Some(g) = self.cur_guild_id() else { return };
        if self.gperms(g) & perm::MANAGE_EMOJIS == 0 {
            return self.toast("No tienes permiso para gestionar emojis".into());
        }
        let Some(path) = pick_file(true) else { return };
        let stem: String = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(32)
            .collect();
        self.ask(
            super::admin::Prompt::EmojiName { guild: g, path },
            "Nombre del emoji",
            "Se usa escribiendo :nombre: (letras, números y _).",
            &stem,
            "nombre",
            "Subir",
            false,
        );
    }

    pub(super) fn upload_emoji(&mut self, guild: Id, path: std::path::PathBuf, name: String) {
        let Some(token) = self.token.clone() else { return };
        let base = self.http.base();
        self.toast("Subiendo el emoji…".into());
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) if att.kind == AttachKind::Image => {
                        s.send(ClientMsg::EmojiCreate { guild_id: guild, name, file: att.id });
                    }
                    Ok(_) => s.toast("Eso no es una imagen".into()),
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    pub fn gs_emoji_delete(&mut self, id: Id) {
        self.send(ClientMsg::EmojiDelete { emoji_id: id });
    }
}
