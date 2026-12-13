//! Emojis usados hace poco: salen primero en el selector.

use super::*;

/// Cuántos se recuerdan (una fila del selector).
const KEEP: usize = 9;

impl State {
    /// Anota un emoji usado (al escribirlo, elegirlo o reaccionar).
    pub(super) fn note_emoji(&mut self, key: &str) {
        let key = proto::split_super(key).0.to_owned();
        if self.cfg.recent_emojis.first() == Some(&key) {
            return;
        }
        self.cfg.recent_emojis.retain(|k| *k != key);
        self.cfg.recent_emojis.insert(0, key);
        self.cfg.recent_emojis.truncate(KEEP);
        self.save_config();
    }

    /// Los recientes que todavía existen (un emoji del servidor pudo borrarse).
    pub(super) fn refresh_recent_emojis(&self) {
        let Some(ui) = self.ui() else { return };
        let items: Vec<EmojiItem> = self
            .cfg
            .recent_emojis
            .iter()
            .filter_map(|k| match k.strip_prefix("c:").and_then(|i| i.parse::<Id>().ok()) {
                Some(id) => self.emoji_any(id).map(|e| EmojiItem {
                    key: k.as_str().into(),
                    name: e.name.as_str().into(),
                    image: self.emoji_image(k),
                    id: id as i32,
                }),
                None => proto::emoji_index(k).map(|_| EmojiItem {
                    key: k.as_str().into(),
                    name: k.as_str().into(),
                    image: self.emoji_image(k),
                    id: 0,
                }),
            })
            .collect();
        ui.global::<AppState>().set_emoji_recent(ModelRc::new(VecModel::from(items)));
    }
}
