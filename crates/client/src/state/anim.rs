//! v0.9.4: fotos de perfil animadas (GIF). Se mueven en tu barra de abajo,
//! en la vista previa de Ajustes y en la tarjeta de perfil.

use super::*;

pub(super) struct Anims {
    /// Cuadros de cada foto animada (id del archivo → cuadros y ms de cada uno).
    frames: HashMap<String, Vec<(Image, u32)>>,
    /// Fotos ya pedidas (animadas o no).
    asked: RefCell<HashSet<String>>,
    timer: Timer,
    start: Instant,
}

impl Anims {
    pub fn new() -> Self {
        Self { frames: HashMap::new(), asked: RefCell::new(HashSet::new()), timer: Timer::default(), start: Instant::now() }
    }

    /// El cuadro que toca ahora.
    fn frame(&self, file: &str) -> Option<Image> {
        let f = self.frames.get(file)?;
        let total: u32 = f.iter().map(|x| x.1).sum::<u32>().max(1);
        let mut t = (self.start.elapsed().as_millis() % total as u128) as u32;
        for (img, ms) in f {
            if t < *ms {
                return Some(img.clone());
            }
            t -= ms;
        }
        f.first().map(|x| x.0.clone())
    }
}

impl State {
    fn avatar_file(&self, user: Id) -> Option<String> {
        self.users.get(&user).and_then(|u| u.avatar.clone())
    }

    /// Pide la versión animada de la foto de alguien (si es un GIF que se mueve).
    pub(super) fn want_anim(&self, user: Id) {
        let Some(file) = self.avatar_file(user) else { return };
        if self.anims.asked.borrow_mut().insert(file.clone()) {
            self.http.request(&file, "", Kind::Anim);
        }
        self.start_anims();
    }

    pub(super) fn on_anim(&mut self, loaded: images::Loaded) {
        if loaded.frames.is_empty() {
            return;
        }
        let frames = loaded.frames.into_iter().map(|(buf, ms)| (Image::from_rgba8(buf), ms)).collect();
        self.anims.frames.insert(loaded.id, frames);
        self.start_anims();
    }

    /// ¿Hay algo animado a la vista? (mi foto o la tarjeta de perfil abierta)
    fn anim_targets(&self) -> (Option<String>, Option<String>) {
        let Some(ui) = self.ui() else { return (None, None) };
        let animated = |f: Option<String>| f.filter(|f| self.anims.frames.contains_key(f));
        let mine = animated(self.me_id().and_then(|id| self.avatar_file(id)));
        let card = if ui.global::<AppState>().get_profile_open() {
            animated(self.avatar_file(ui.global::<AppState>().get_profile().id as Id))
        } else {
            None
        };
        (mine, card)
    }

    pub(super) fn start_anims(&self) {
        if self.cfg.reduce_motion || self.anims.timer.running() {
            return;
        }
        if self.anim_targets() == (None, None) {
            return;
        }
        self.anims.timer.start(TimerMode::Repeated, Duration::from_millis(50), || {
            with(|s| s.tick_anims());
        });
    }

    fn tick_anims(&mut self) {
        let Some(ui) = self.ui() else { return };
        let (mine, card) = self.anim_targets();
        if self.cfg.reduce_motion || (mine.is_none() && card.is_none()) {
            self.anims.timer.stop();
            return;
        }
        // Ventana minimizada: no hace falta mover nada
        if ui.window().is_minimized() {
            return;
        }
        if let Some(img) = mine.and_then(|f| self.anims.frame(&f)) {
            ui.global::<AppState>().set_me_avatar(img);
        }
        if let Some(img) = card.and_then(|f| self.anims.frame(&f)) {
            let mut p = ui.global::<AppState>().get_profile();
            p.avatar = img;
            ui.global::<AppState>().set_profile(p);
        }
    }
}
