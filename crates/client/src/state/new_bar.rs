//! Barra "N mensajes nuevos desde las 18:30" al entrar a un chat con mensajes sin leer.

use super::*;

impl State {
    /// Al abrir un chat (o ninguno): muestra u oculta la barra.
    pub(super) fn show_new_bar(&mut self, ch: Option<Id>, n: i32) {
        let Some(ui) = self.ui() else { return };
        let ch = ch.filter(|_| n > 0);
        self.reads.new_bar = ch;
        let since = ch.and_then(|c| self.first_unread(c)).map(|m| fmt_time(m.created_at)).unwrap_or_default();
        ui.global::<AppState>().set_new_count(if ch.is_some() { n } else { 0 });
        ui.global::<AppState>().set_new_since(since.into());
    }

    /// El primer mensaje después de la línea de "nuevos".
    fn first_unread(&self, ch: Id) -> Option<&Message> {
        let marker = *self.read_marker.get(&ch)?;
        self.cache.get(&ch)?.msgs.iter().find(|m| m.id > marker)
    }

    pub fn new_bar_jump(&mut self) {
        let Some(ch) = self.reads.new_bar else { return };
        if let Some(id) = self.first_unread(ch).map(|m| m.id) {
            self.goto_in(ch, id);
        }
        self.show_new_bar(None, 0);
    }

    pub fn new_bar_dismiss(&mut self) {
        if let Some(ch) = self.reads.new_bar {
            self.read_marker.remove(&ch);
            self.refresh_messages(false);
        }
        self.show_new_bar(None, 0);
    }
}
