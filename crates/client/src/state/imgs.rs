//! Imágenes: avatares, íconos y miniaturas.

use super::*;

impl State {
    // ---------- imágenes ----------

    /// `name` vacío = caché interna; con nombre = se guarda en tu carpeta de archivos.
    pub(super) fn image(&self, id: &str, name: &str, kind: Kind) -> Option<Image> {
        let key = (id.to_owned(), kind);
        let mut c = self.images.borrow_mut();
        if let Some(img) = c.map.get(&key) {
            return Some(img.clone());
        }
        if c.pending.insert(key) {
            self.http.request(id, name, kind);
        }
        None
    }

    pub(super) fn avatar_of(&self, id: Id) -> (Image, bool) {
        let a = self.users.get(&id).and_then(|u| u.avatar.clone());
        match a.and_then(|a| self.image(&a, "", Kind::Avatar)) {
            Some(img) => (img, true),
            None => (Image::default(), false),
        }
    }

    pub fn on_image(&mut self, loaded: images::Loaded) {
        if loaded.kind == Kind::Anim {
            self.on_anim(loaded);
            return;
        }
        let img = Image::from_rgba8(loaded.buf);
        {
            let mut c = self.images.borrow_mut();
            let key = (loaded.id.clone(), loaded.kind);
            c.pending.remove(&key);
            c.map.insert(key, img.clone());
            // Que no crezca sin fin: miniaturas y fotos de sobra se sueltan
            if c.map.len() > 400 {
                let drop: Vec<_> = c.map.keys().filter(|k| k.1 == Kind::Full).cloned().collect();
                for k in drop {
                    c.map.remove(&k);
                }
            }
        }
        if loaded.kind == Kind::Thumb || loaded.kind == Kind::Avatar {
            self.prefs_image_loaded(&loaded.id);
        }
        if loaded.kind == Kind::Full {
            if let (Some((id, _)), Some(ui)) = (&self.viewer, self.ui()) {
                if *id == loaded.id {
                    ui.global::<AppState>().set_viewer_image(img);
                }
            }
            return;
        }
        // Agrupar repintados (llegan muchas imágenes juntas)
        if !self.refresh_timer.running() {
            self.refresh_timer.start(TimerMode::SingleShot, Duration::from_millis(60), || {
                with(|s| {
                    s.refresh_people();
                    s.refresh_messages(false);
                    s.refresh_me();
                    s.refresh_guild_header();
                    s.refresh_header();
                });
            });
        }
    }

    pub(super) fn person(&self, u: &User, status: Status, tag: i32, channel: Id, unread: i32) -> PersonItem {
        let known = self.users.get(&u.id).unwrap_or(u);
        let (avatar, has_avatar) = self.avatar_of(u.id);
        PersonItem {
            id: u.id as i32,
            name: known.username.as_str().into(),
            initial: initial(&known.username).into(),
            color: color_for(&known.username),
            avatar,
            has_avatar,
            status: status_int(status),
            status_text: self.status_line(u.id, &known.status_text).into(),
            tag,
            channel: channel as i32,
            unread,
            name_color: Color::default(),
            colored: false,
            badge_text: SharedString::new(),
        }
    }
}
