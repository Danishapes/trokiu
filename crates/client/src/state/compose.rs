//! Escribir, responder, editar y reaccionar.

use super::*;

impl State {
    // ---------- escribir ----------

    pub fn send_message(&mut self, text: &str) {
        self.clear_suggestions();
        // Con archivos en la bandeja, el texto va con ellos
        if self.tray_has_files() && self.editing.is_none() {
            return self.tray_send();
        }
        // Emojis de otros servidores: se mandan con su id para que se vean en cualquier chat
        let tagged = self.tag_emojis(text);
        let text = tagged.as_str();
        let Some(channel_id) = self.chat_channel() else { return };
        if let Some(id) = self.editing.take() {
            match proto::clean_message(text) {
                Ok(content) => self.send(ClientMsg::EditMessage { message_id: id, content }),
                Err(e) => return self.toast(e.into()),
            }
        } else {
            match proto::clean_message(text) {
                Ok(content) => {
                    self.typing_sent = None;
                    let reply_to = self.reply_to.take();
                    self.send(ClientMsg::Send { channel_id, content, reply_to, attachment: None, attachments: Vec::new() });
                }
                Err(e) => return self.toast(e.into()),
            }
        }
        self.reply_to = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_draft("".into());
            ui.global::<AppState>().set_reply_active(false);
            ui.global::<AppState>().set_edit_active(false);
        }
    }

    pub(super) fn find_msg(&self, id: Id) -> Option<&Message> {
        self.chat_channel()
            .and_then(|c| self.cache.get(&c))
            .and_then(|c| c.msgs.iter().find(|m| m.id == id))
            .or_else(|| self.cache.values().find_map(|c| c.msgs.iter().find(|m| m.id == id)))
    }

    pub fn start_reply(&mut self, id: Id) {
        let Some(author) = self.find_msg(id).map(|m| m.author.username.clone()) else { return };
        self.reply_to = Some(id);
        self.editing = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_reply_author(author.into());
            ui.global::<AppState>().set_reply_active(true);
            ui.global::<AppState>().set_edit_active(false);
            ui.invoke_focus_composer();
        }
    }

    pub fn start_edit(&mut self, id: Id) {
        let Some(content) = self.find_msg(id).map(|m| m.content.clone()) else { return };
        self.editing = Some(id);
        self.reply_to = None;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_draft(content.into());
            ui.global::<AppState>().set_edit_active(true);
            ui.global::<AppState>().set_reply_active(false);
            ui.invoke_focus_composer();
        }
    }

    pub fn cancel_compose(&mut self) {
        let was_editing = self.editing.take().is_some();
        self.reply_to = None;
        if let Some(ui) = self.ui() {
            if was_editing {
                ui.global::<AppState>().set_draft("".into());
            }
            ui.global::<AppState>().set_reply_active(false);
            ui.global::<AppState>().set_edit_active(false);
        }
    }

    pub fn delete_message(&mut self, message_id: Id) {
        self.send(ClientMsg::DeleteMessage { message_id });
    }

    pub fn react(&mut self, message_id: Id, emoji: &str) {
        let me = self.me_id().unwrap_or(-1);
        let on = !self
            .find_msg(message_id)
            .is_some_and(|m| m.reactions.iter().any(|r| r.emoji == emoji && r.users.contains(&me)));
        if on {
            self.note_emoji(emoji);
        }
        self.send(ClientMsg::React { message_id, emoji: emoji.into(), on });
    }

    /// Se llama en cada tecla; solo avisa al servidor cada 3 s.
    pub fn typing(&mut self) {
        let Some(channel_id) = self.chat_channel() else { return };
        if self.editing.is_some() {
            return;
        }
        let due = match self.typing_sent {
            Some((ch, at)) => ch != channel_id || at.elapsed() >= TYPING_SEND_EVERY,
            None => true,
        };
        if due {
            self.typing_sent = Some((channel_id, Instant::now()));
            self.send(ClientMsg::Typing { channel_id });
        }
    }
}

impl State {
    /// ↑ con la caja vacía: edita tu último mensaje de este chat.
    pub fn edit_last(&mut self) {
        let (Some(ch), Some(me)) = (self.chat_channel(), self.me_id()) else { return };
        let last = self.cache.get(&ch).and_then(|c| {
            c.msgs.iter().rev().find(|m| m.author.id == me && m.call.is_none() && m.forwarded.is_none()).map(|m| m.id)
        });
        if let Some(id) = last {
            self.start_edit(id);
        }
    }
}
