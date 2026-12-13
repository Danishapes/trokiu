//! Más cosas del menú de un mensaje: marcar como no leído y los enlaces a mensajes.

use super::*;
use crate::markdown::{CHANNEL_LINK, MSG_LINK, parse_msg_link};

impl State {
    /// Marcar como no leído desde este mensaje (incluido), aquí y en el servidor.
    pub fn mark_unread(&mut self, id: Id) {
        let Some((ch, me)) = self.find_msg(id).map(|m| m.channel_id).zip(self.me_id()) else { return };
        let Some(c) = self.cache.get(&ch) else { return };
        let count = c.msgs.iter().filter(|m| m.id >= id && m.author.id != me).count().max(1) as i32;
        let marker = c.msgs.iter().rev().find(|m| m.id < id).map_or(0, |m| m.id);
        let is_dm = self.dms.iter().any(|d| d.channel_id == ch);
        self.unread.insert(ch, Unread { count, mentions: if is_dm { count } else { 0 } });
        self.read_marker.insert(ch, marker);
        // Mientras sigas en este chat no se vuelve a marcar como leído
        self.reads.hold = Some(ch);
        self.send(ClientMsg::MarkUnread { channel_id: ch, message_id: id });
        self.refresh_messages(false);
        self.refresh_guilds();
        self.refresh_sidebar();
        self.refresh_dms();
        self.refresh_badges();
        self.toast("Marcado como no leído".into());
    }

    pub fn copy_message_link(&mut self, id: Id) {
        let Some(ch) = self.find_msg(id).map(|m| m.channel_id) else { return };
        if copy_to_clipboard(&format!("{MSG_LINK}{ch}/{id}")) {
            self.toast("Enlace del mensaje copiado".into());
        }
    }

    /// Clic en un enlace: los de mensajes de Trokiu se abren aquí mismo.
    pub fn open_link(&mut self, url: &str) {
        if let Some(ch) = url.strip_prefix(CHANNEL_LINK).and_then(|c| c.parse::<Id>().ok()) {
            return self.open_any(ch);
        }
        let Some((ch, id)) = parse_msg_link(url) else {
            return winsys::open_url(url);
        };
        if self.channel_name(ch).is_none() {
            return self.toast("No tienes acceso a ese mensaje".into());
        }
        if self.chat_channel() != Some(ch) {
            self.open_any(ch);
        }
        self.goto_in(ch, id);
    }
}

impl State {
    /// El primer enlace a un mensaje dentro del texto: (enlace, autor, trozo).
    /// Si el mensaje no está cargado, sale sin autor y con un texto de ayuda.
    pub(super) fn quote_of(&self, content: &str) -> Option<(String, String, String)> {
        let start = content.find(MSG_LINK)?;
        let url: String = content[start..].chars().take_while(|c| !c.is_whitespace()).collect();
        let (ch, id) = parse_msg_link(&url)?;
        let place = match self.channel_name(ch) {
            Some((n, ChannelKind::Text, _)) => format!(" en #{n}"),
            _ => String::new(),
        };
        Some(match self.find_msg(id) {
            Some(m) => {
                let text = proto::hide_spoilers(&m.content);
                let mut snippet: String = text.chars().take(140).collect();
                if text.chars().count() > 140 {
                    snippet.push('…');
                }
                if snippet.is_empty() {
                    snippet = m.attachment.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                }
                (url, format!("{}{place}", m.author.username), snippet)
            }
            None => (url, String::new(), format!("Toca para ver el mensaje{place}")),
        })
    }
}
