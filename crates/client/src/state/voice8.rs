//! v0.8: pulsar para hablar y sensibilidad, sonidos al entrar/salir de la voz,
//! elegir qué pantalla ver, audio de la pantalla, mesa de sonidos,
//! "Jugando a…" y grupos de mensajes privados.

use std::sync::Arc;

use trokiu_proto::{GroupInfo, Sound};

use super::*;
use crate::{EmojiItem, PickItem, clip};

pub(super) struct V8 {
    /// Pantallas de otros que elegiste ver.
    pub watching: HashSet<u32>,
    /// Quiénes estaban en tu sala (para los sonidos de entrar/salir).
    prev_voice: Option<(Id, Vec<Id>)>,
    /// Sonidos ya decodificados.
    clips: HashMap<Id, Arc<Vec<f32>>>,
    /// "Jugando a …" de cada persona.
    pub activities: HashMap<Id, String>,
    pub my_game: Option<String>,
    game_timer: Timer,
    picks: Vec<(Id, bool)>,
    group_add: Option<Id>,
    /// Abrir el grupo cuando llegue (lo acabas de crear).
    open_new_group: bool,
    m_sounds: Rc<VecModel<EmojiItem>>,
    m_gs_sounds: Rc<VecModel<EmojiItem>>,
    m_picks: Rc<VecModel<PickItem>>,
    m_dm_members: Rc<VecModel<PersonItem>>,
}

impl V8 {
    pub fn new() -> Self {
        Self {
            watching: HashSet::new(),
            prev_voice: None,
            clips: HashMap::new(),
            activities: HashMap::new(),
            my_game: None,
            game_timer: Timer::default(),
            picks: Vec::new(),
            group_add: None,
            open_new_group: false,
            m_sounds: model(),
            m_gs_sounds: model(),
            m_picks: model(),
            m_dm_members: model(),
        }
    }

    pub fn attach(&self, ui: &AppWindow, cfg: &Config, voice_tx: &UnboundedSender<VoiceCmd>) {
        ui.global::<AppState>().set_sounds(ModelRc::from(self.m_sounds.clone()));
        ui.global::<AppState>().set_gs_sounds(ModelRc::from(self.m_gs_sounds.clone()));
        ui.global::<AppState>().set_group_picks(ModelRc::from(self.m_picks.clone()));
        ui.global::<AppState>().set_dm_members(ModelRc::from(self.m_dm_members.clone()));
        ui.global::<AppState>().set_ptt_on(cfg.ptt);
        ui.global::<AppState>().set_ptt_key_name(cfg.ptt_key.as_ref().map(|k| k.1.clone()).unwrap_or_else(|| "Elegir tecla".into()).into());
        ui.global::<AppState>().set_gate_auto(cfg.gate_db.is_none());
        ui.global::<AppState>().set_gate_db(cfg.gate_db.unwrap_or(-45.0));
        ui.global::<AppState>().set_share_activity(!cfg.no_share_activity);
        let _ = voice_tx.send(input_mode(cfg));
        // Cada 20 s: ¿a qué estás jugando? (en otro hilo: no traba la ventana)
        self.game_timer.start(TimerMode::Repeated, Duration::from_secs(20), || {
            let custom = with(|s| (!s.cfg.no_share_activity && s.token.is_some()).then(|| s.cfg.games.clone())).flatten();
            if let Some(custom) = custom {
                std::thread::spawn(move || {
                    let game = super::streamer::detect_game(&winsys::running_exes(), &custom);
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|s| s.on_game(game));
                    });
                });
            }
        });
    }
}

fn input_mode(cfg: &Config) -> VoiceCmd {
    VoiceCmd::SetInputMode {
        ptt: if cfg.ptt { Some(cfg.ptt_key.as_ref().map(|k| k.0).unwrap_or(0x56)) } else { None },
        gate: cfg.gate_db.map(|db| 10f32.powf(db / 20.0)),
    }
}

/// Tecla que Slint nos da → tecla virtual de Windows (y nombre para mostrar).
pub(super) fn vk_of(text: &str) -> Option<(u32, String)> {
    match text {
        "mouse4" => return Some((0x05, "Ratón 4".into())),
        "mouse5" => return Some((0x06, "Ratón 5".into())),
        " " => return Some((0x20, "Espacio".into())),
        "\t" => return Some((0x09, "Tab".into())),
        "`" => return Some((0xC0, "`".into())),
        _ => {}
    }
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match c as u32 {
        0x10 => Some((0x10, "Shift".into())),
        0x11 => Some((0x11, "Ctrl".into())),
        0x12 => Some((0x12, "Alt".into())),
        0x14 => Some((0x14, "Bloq Mayús".into())),
        // F1..F24 en Slint son U+F704..
        n @ 0xF704..=0xF71B => {
            let f = n - 0xF704 + 1;
            Some((0x70 + f - 1, format!("F{f}")))
        }
        _ if c.is_ascii_alphanumeric() => {
            let up = c.to_ascii_uppercase();
            Some((up as u32, up.to_string()))
        }
        _ => None,
    }
}

impl State {
    // ---------- pulsar para hablar y sensibilidad ----------

    pub fn set_ptt(&mut self, on: bool) {
        self.cfg.ptt = on;
        if on && self.cfg.ptt_key.is_none() {
            self.cfg.ptt_key = Some((0x56, "V".into()));
        }
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_ptt_on(on);
            ui.global::<AppState>().set_ptt_key_name(self.cfg.ptt_key.as_ref().map(|k| k.1.clone()).unwrap_or_default().into());
        }
        let _ = self.voice_tx.send(input_mode(&self.cfg));
    }

    pub fn ptt_key(&mut self, text: &str) {
        let Some(ui) = self.ui() else { return };
        match vk_of(text) {
            Some(k) => {
                ui.global::<AppState>().set_ptt_key_name(k.1.as_str().into());
                self.cfg.ptt_key = Some(k);
                ui.global::<AppState>().set_ptt_capturing(false);
                self.save_config();
                let _ = self.voice_tx.send(input_mode(&self.cfg));
            }
            None => self.toast("Esa tecla no sirve; prueba con una letra, F1-F12, Ctrl, Alt o un botón lateral del ratón".into()),
        }
    }

    pub fn set_gate(&mut self, auto: bool, db: f32) {
        self.cfg.gate_db = if auto { None } else { Some(db.clamp(-70.0, -10.0)) };
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_gate_auto(auto);
        }
        let _ = self.voice_tx.send(input_mode(&self.cfg));
    }

    // ---------- sonidos de la voz ----------

    /// Alguien entró o salió de tu sala: suena.
    pub(super) fn voice_cues(&mut self, channel_id: Id) {
        if self.my_voice != Some(channel_id) {
            return;
        }
        let me = self.me_id();
        let now: Vec<Id> = self.voice_members.get(&channel_id).map(|l| l.iter().map(|m| m.user.id).collect()).unwrap_or_default();
        let sounds = !self.cfg.no_sounds;
        match &self.v8.prev_voice {
            Some((c, before)) if *c == channel_id => {
                let joined = now.iter().any(|u| !before.contains(u) && Some(*u) != me);
                let left = before.iter().any(|u| !now.contains(u) && Some(*u) != me);
                if sounds && joined {
                    notify::voice_join();
                } else if sounds && left {
                    notify::voice_leave();
                }
            }
            _ => {
                // Acabas de entrar
                if sounds && now.iter().any(|u| Some(*u) == me) {
                    notify::voice_join();
                }
            }
        }
        // Quien dejó de compartir pantalla ya no está "en vivo"
        let sharing: HashSet<u32> = self
            .voice_members
            .get(&channel_id)
            .map(|l| l.iter().filter(|m| m.screen).map(|m| m.user.id as u32).collect())
            .unwrap_or_default();
        self.v8.watching.retain(|u| sharing.contains(u));
        self.v8.prev_voice = Some((channel_id, now));
    }

    pub(super) fn voice_left_cue(&mut self) {
        if self.v8.prev_voice.take().is_some() && !self.cfg.no_sounds {
            notify::voice_leave();
        }
        self.v8.watching.clear();
    }

    pub(super) fn mute_cue(&self, muted: bool) {
        if self.my_voice.is_some() && !self.cfg.no_sounds {
            if muted { notify::mute_on() } else { notify::mute_off() }
        }
    }

    // ---------- elegir qué pantalla ver ----------

    /// Al entrar a una sala: solo recibes las pantallas que elijas ver.
    pub(super) fn watch_opt_in(&mut self) {
        self.v8.watching.clear();
        self.send(ClientMsg::VideoWatch { user_id: 0, on: false });
    }

    pub fn watch_stream(&mut self, user: Id, on: bool) {
        if on {
            self.v8.watching.insert(user as u32);
        } else {
            self.v8.watching.remove(&(user as u32));
            self.frames.remove(&(user as u32, 1));
        }
        self.send(ClientMsg::VideoWatch { user_id: user, on });
        self.refresh_tiles();
    }

    /// ¿Esta pantalla de otro se muestra como "en vivo" (sin verla todavía)?
    pub(super) fn is_live_unwatched(&self, user: Id) -> bool {
        Some(user) != self.me_id() && !self.v8.watching.contains(&(user as u32))
    }

    // ---------- audio de la pantalla ----------

    pub(super) fn screen_audio(&self, on: bool) {
        let _ = self.voice_tx.send(VoiceCmd::ScreenAudio(on));
    }

    // ---------- mesa de sonidos ----------

    fn voice_guild(&self) -> Option<Id> {
        let v = self.my_voice?;
        self.guilds.iter().find(|g| g.channels.iter().any(|c| c.id == v)).map(|g| g.id)
    }

    fn sound(&self, id: Id) -> Option<&Sound> {
        self.guilds.iter().flat_map(|g| g.sounds.iter()).find(|s| s.id == id)
    }

    pub(super) fn refresh_sounds(&self) {
        // Los del servidor de la llamada primero y después los de todos mis servidores
        // (sirven en cualquier llamada, también por privado)
        let cur = self.voice_guild();
        let mut guilds: Vec<&Guild> = self.guilds.iter().collect();
        guilds.sort_by_key(|g| Some(g.id) != cur);
        let list: Vec<EmojiItem> = guilds
            .iter()
            .flat_map(|g| g.sounds.iter())
            .map(|s| EmojiItem { key: s.id.to_string().into(), name: s.name.as_str().into(), image: Image::default(), id: s.id as i32 })
            .collect();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_has_sounds(!list.is_empty());
        }
        self.v8.m_sounds.set_vec(list);
    }

    pub fn play_sound(&mut self, id: Id) {
        self.send(ClientMsg::SoundPlay { sound_id: id });
    }

    /// Alguien tocó un sonido en tu sala: se baja (una vez), se decodifica y suena.
    pub(super) fn on_sound_played(&mut self, sound_id: Id, file: String) {
        if let Some(pcm) = self.v8.clips.get(&sound_id) {
            let _ = self.voice_tx.send(VoiceCmd::PlayClip(pcm.as_ref().clone()));
            return;
        }
        // Los sonidos de otros servidores llegan con su archivo
        let Some(file) = self.sound(sound_id).map(|s| s.file.clone()).or((!file.is_empty()).then_some(file)) else { return };
        let base = self.http.base();
        std::thread::spawn(move || {
            let res = images::download(&base, &file, "", |_, _| {})
                .and_then(|p| std::fs::read(p).map_err(|e| e.to_string()))
                .and_then(clip::decode);
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(pcm) => {
                        let _ = s.voice_tx.send(VoiceCmd::PlayClip(pcm.clone()));
                        s.v8.clips.insert(sound_id, Arc::new(pcm));
                    }
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    pub(super) fn refresh_gs_sounds(&self, gid: Option<Id>) {
        let items: Vec<EmojiItem> = gid
            .and_then(|g| self.guild(g))
            .map(|g| {
                g.sounds
                    .iter()
                    .map(|s| EmojiItem { key: s.id.to_string().into(), name: s.name.as_str().into(), image: Image::default(), id: s.id as i32 })
                    .collect()
            })
            .unwrap_or_default();
        self.v8.m_gs_sounds.set_vec(items);
    }

    pub fn gs_sound_upload(&mut self) {
        let View::Guild(g) = self.view else { return };
        if self.gperms(g) & proto::perm::MANAGE_EMOJIS == 0 {
            return self.toast("No tienes permiso para gestionar los sonidos".into());
        }
        let Some(path) = pick_audio() else { return };
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > proto::MAX_SOUND_BYTES {
            return self.toast("Ese sonido pesa más de 1 MB: usa uno más corto".into());
        }
        if let Err(e) = std::fs::read(&path).map_err(|e| e.to_string()).and_then(clip::decode) {
            return self.toast(e);
        }
        let stem: String = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default().chars().take(24).collect();
        self.ask(super::admin::Prompt::SoundName { guild: g, path }, "Nombre del sonido", "Así aparece en la mesa de sonidos.", &stem, "Nombre", "Subir", false);
    }

    pub(super) fn upload_sound(&mut self, guild: Id, path: std::path::PathBuf, name: String) {
        let Some(token) = self.token.clone() else { return };
        let base = self.http.base();
        self.toast("Subiendo el sonido…".into());
        std::thread::spawn(move || {
            let res = images::upload(&base, &token, &path, |_, _| {});
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(att) => s.send(ClientMsg::SoundCreate { guild_id: guild, name, file: att.id }),
                    Err(e) => s.toast(e),
                });
            });
        });
    }

    pub fn gs_sound_delete(&mut self, id: Id) {
        self.send(ClientMsg::SoundDelete { sound_id: id });
    }

    // ---------- "Jugando a …" ----------

    pub(super) fn on_game(&mut self, game: Option<String>) {
        if self.cfg.no_share_activity || game == self.v8.my_game {
            return;
        }
        self.v8.my_game = game.clone();
        self.send(ClientMsg::SetActivity { text: game });
        self.render_games();
    }

    pub fn set_share_activity(&mut self, on: bool) {
        self.cfg.no_share_activity = !on;
        self.save_config();
        if !on && self.v8.my_game.take().is_some() {
            self.send(ClientMsg::SetActivity { text: None });
        }
        self.render_games();
    }

    pub(super) fn on_activity(&mut self, user: Id, text: Option<String>) {
        match text {
            Some(t) => self.v8.activities.insert(user, t),
            None => self.v8.activities.remove(&user),
        };
        self.refresh_people();
    }

    /// Texto bajo el nombre: lo que juega manda sobre el estado personalizado.
    pub(super) fn status_line(&self, user: Id, custom: &str) -> String {
        match self.v8.activities.get(&user) {
            Some(g) => format!("Jugando a {g}"),
            None => custom.to_owned(),
        }
    }

    // ---------- grupos ----------

    pub(super) fn group_title(&self, g: &GroupInfo) -> String {
        if !g.name.trim().is_empty() {
            return g.name.clone();
        }
        let me = self.me_id();
        let names: Vec<&str> = g.members.iter().filter(|u| Some(u.id) != me).map(|u| u.username.as_str()).collect();
        names.join(", ")
    }

    /// Fila de la lista de privados para un grupo.
    pub(super) fn group_person(&self, d: &Dm, g: &GroupInfo) -> PersonItem {
        let title = self.group_title(g);
        // Foto del grupo (si le pusieron)
        let icon = g.icon.as_deref().and_then(|i| self.image(i, "", Kind::Avatar));
        PersonItem {
            id: d.user.id as i32,
            name: title.as_str().into(),
            initial: initial(&title).into(),
            color: color_for(&title),
            status: -1,
            status_text: format!("{} miembros", g.members.len()).into(),
            channel: d.channel_id as i32,
            unread: self.badge_for(d.channel_id),
            has_avatar: icon.is_some(),
            avatar: icon.unwrap_or_default(),
            ..Default::default()
        }
    }

    pub(super) fn refresh_group_panel(&self, g: Option<&GroupInfo>) {
        let Some(ui) = self.ui() else { return };
        ui.global::<AppState>().set_dm_is_group(g.is_some());
        let items: Vec<PersonItem> = g
            .map(|g| {
                g.members
                    .iter()
                    .map(|u| {
                        let mut p = self.person(u, self.user_status(u.id), i32::from(u.id == g.owner), 0, 0);
                        p.unread = 0;
                        p
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.v8.m_dm_members.set_vec(items);
    }

    /// Llegó un privado o grupo (nuevo o actualizado). Devuelve si ya lo manejó.
    pub(super) fn on_group_opened(&mut self, dm: Dm) -> bool {
        let Some(g) = dm.group.clone() else { return false };
        for u in &g.members {
            self.remember(u);
        }
        let ch = dm.channel_id;
        let is_new = !self.dms.iter().any(|d| d.channel_id == ch);
        match self.dms.iter_mut().find(|d| d.channel_id == ch) {
            Some(x) => *x = dm,
            None => self.dms.insert(0, dm),
        }
        if is_new && self.v8.open_new_group && Some(g.owner) == self.me_id() {
            self.v8.open_new_group = false;
            self.open_dm(Some(ch));
        } else {
            self.refresh_dms();
            if self.current_dm == Some(ch) {
                self.refresh_header();
            }
        }
        true
    }

    pub(super) fn on_dm_removed(&mut self, channel: Id) {
        self.dms.retain(|d| d.channel_id != channel);
        if self.current_dm == Some(channel) {
            self.open_dm(None);
        }
        self.refresh_dms();
    }

    fn fill_picks(&mut self, exclude: &[Id]) {
        let mut friends: Vec<&Friend> =
            self.friends.iter().filter(|f| f.state == FriendState::Friend && !exclude.contains(&f.user.id)).collect();
        friends.sort_by_key(|f| f.user.username.to_lowercase());
        self.v8.picks = friends.iter().map(|f| (f.user.id, false)).collect();
        self.refresh_picks();
    }

    fn refresh_picks(&self) {
        let items: Vec<PickItem> = self
            .v8
            .picks
            .iter()
            .filter_map(|(id, on)| {
                let f = self.friends.iter().find(|f| f.user.id == *id)?;
                let (avatar, has_avatar) = self.avatar_of(*id);
                Some(PickItem {
                    id: *id as i32,
                    name: f.user.username.as_str().into(),
                    initial: initial(&f.user.username).into(),
                    color: color_for(&f.user.username),
                    avatar,
                    has_avatar,
                    on: *on,
                })
            })
            .collect();
        self.v8.m_picks.set_vec(items);
    }

    pub fn open_group_create(&mut self) {
        self.v8.group_add = None;
        self.fill_picks(&[]);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_group_add_mode(false);
            ui.global::<AppState>().set_group_name("".into());
            ui.global::<AppState>().set_group_open(true);
        }
    }

    pub fn group_add_open(&mut self) {
        let Some(ch) = self.current_dm else { return };
        let members: Vec<Id> = self
            .dms
            .iter()
            .find(|d| d.channel_id == ch)
            .and_then(|d| d.group.as_ref())
            .map(|g| g.members.iter().map(|u| u.id).collect())
            .unwrap_or_default();
        self.v8.group_add = Some(ch);
        self.fill_picks(&members);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_group_add_mode(true);
            ui.global::<AppState>().set_group_open(true);
        }
    }

    pub fn group_toggle(&mut self, id: Id) {
        if let Some(p) = self.v8.picks.iter_mut().find(|p| p.0 == id) {
            p.1 = !p.1;
        }
        self.refresh_picks();
    }

    pub fn group_confirm(&mut self) {
        let Some(ui) = self.ui() else { return };
        let chosen: Vec<Id> = self.v8.picks.iter().filter(|p| p.1).map(|p| p.0).collect();
        match self.v8.group_add {
            Some(ch) => {
                for u in chosen {
                    self.send(ClientMsg::GroupAdd { channel_id: ch, user_id: u });
                }
            }
            None => {
                if chosen.len() < 2 {
                    return self.toast("Elige al menos 2 amigos (para uno solo, escríbele por privado)".into());
                }
                if chosen.len() > proto::MAX_GROUP - 1 {
                    return self.toast("Un grupo puede tener hasta 10 personas contándote".into());
                }
                self.v8.open_new_group = true;
                self.send(ClientMsg::GroupCreate { user_ids: chosen, name: ui.global::<AppState>().get_group_name().to_string() });
            }
        }
        ui.global::<AppState>().set_group_open(false);
    }

    pub fn group_leave(&mut self) {
        let Some(ch) = self.current_dm else { return };
        self.confirm(super::admin::Prompt::GroupLeave(ch), "¿Salir del grupo?", "Ya no verás sus mensajes. Te pueden volver a meter.", "Salir");
    }

    pub fn group_rename(&mut self) {
        let Some(ch) = self.current_dm else { return };
        let cur = self.dms.iter().find(|d| d.channel_id == ch).and_then(|d| d.group.as_ref()).map(|g| g.name.clone()).unwrap_or_default();
        self.ask(super::admin::Prompt::GroupRename(ch), "Nombre del grupo", "", &cur, "Nombre del grupo", "Guardar", false);
    }
}

#[cfg(windows)]
fn pick_audio() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new().set_title("Elige un sonido").add_filter("Sonidos", &["mp3", "ogg", "wav"]).pick_file()
}

#[cfg(not(windows))]
fn pick_audio() -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert_eq!(super::vk_of("v").map(|k| k.0), Some(0x56));
        assert_eq!(super::vk_of("\u{11}").map(|k| k.1), Some("Ctrl".to_string()));
        assert_eq!(super::vk_of("\u{F704}").map(|k| k.0), Some(0x70));
        assert_eq!(super::vk_of("mouse4").map(|k| k.0), Some(0x05));
        assert!(super::vk_of("ñ").is_none());
    }
}
