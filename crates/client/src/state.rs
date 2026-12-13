//! Estado de la app. Vive solo en el hilo de la interfaz.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

use chrono::{Local, TimeZone};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::mpsc::UnboundedSender;
use trokiu_proto::{
    self as proto, AttachKind, ChannelKind, ClientMsg, Dm, Friend, FriendState, Guild, HISTORY_PAGE, Id, Member, Message,
    ServerMsg, Status, User, VoiceMember, voice::parse_key_hex,
};

mod admin;
mod msgs;
mod voice8;
mod app9;
mod imgs;
mod session;
mod events;
mod incoming;
mod nav;
mod compose;
mod files;
mod actions;
mod social;
mod voice_room;
mod render;
mod render_msgs;
mod util;
mod calls;
mod reads;
mod prefs;
mod local94;
mod streamer;
mod hotkeys;
mod anim;
mod goto;
mod extras;
mod dm_panel;
mod voice_notes;
mod guild_look;
mod active_now;
mod search;
mod msg_tools;
mod mutes;
mod recent_emojis;
mod new_bar;
mod tray;
mod synced;
use util::*;

use crate::{
    AppState, AppWindow, ChannelItem, EmojiItem, GuildItem, MsgItem, PersonItem, ReactionItem, RunItem, SourceItem, SuggestItem, TextBlock, Tile,
    TrayItem, VoiceChannelItem, VoiceUserItem,
    audio,
    config::{self, Config},
    images::{self, Http, Kind},
    net::{Cmd, Event},
    notify,
    video::{self, ScreenPick, VideoCmd, VideoEvent},
    winsys,
    voice::{VoiceCmd, VoiceEvent},
};

/// Máximo de mensajes guardados en memoria por canal (lo viejo se pide de nuevo).
const MAX_CACHED: usize = 300;
const TYPING_SEND_EVERY: Duration = Duration::from_secs(3);
const TYPING_SHOW_FOR: Duration = Duration::from_secs(6);

struct ChanCache {
    msgs: VecDeque<Message>,
    has_more: bool,
    loading: bool,
}

#[derive(Default, Clone, Copy)]
struct Unread {
    count: i32,
    mentions: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Home,
    Guild(Id),
}

#[derive(Default)]
struct ImgCache {
    map: HashMap<(String, Kind), Image>,
    pending: HashSet<(String, Kind)>,
}

pub struct State {
    ui: slint::Weak<AppWindow>,
    tx: UnboundedSender<Cmd>,
    voice_tx: UnboundedSender<VoiceCmd>,
    video_tx: std::sync::mpsc::Sender<VideoCmd>,
    http: Http,
    cfg: Config,
    server: String,
    token: Option<String>,
    me: Option<User>,
    my_status: Status,
    guilds: Vec<Guild>,
    view: View,
    current_dm: Option<Id>,
    cur_channel: Option<Id>,
    last_channel: HashMap<Id, Id>,
    cache: HashMap<Id, ChanCache>,
    members: HashMap<Id, Vec<Member>>,
    users: HashMap<Id, User>,
    presence: HashMap<Id, Status>,
    friends: Vec<Friend>,
    dms: Vec<Dm>,
    unread: HashMap<Id, Unread>,
    typing: HashMap<Id, Vec<(String, Instant)>>,
    typing_sent: Option<(Id, Instant)>,
    reply_to: Option<Id>,
    editing: Option<Id>,
    call_after_open: Option<Id>,
    images: RefCell<ImgCache>,
    refresh_timer: Timer,
    toast_timer: Timer,
    typing_timer: Timer,
    ring_timer: Timer,
    // voz y video
    voice_members: HashMap<Id, Vec<VoiceMember>>,
    speaking: HashSet<Id>,
    my_voice: Option<Id>,
    muted: bool,
    deafened: bool,
    noise: bool,
    mic_test: bool,
    camera: bool,
    screen: bool,
    frames: HashMap<(u32, u8), Image>,
    ringing: Option<(Id, User)>,
    viewer: Option<(String, String)>,
    // v0.5
    /// Último mensaje leído al abrir un canal (para la línea de "NUEVOS").
    read_marker: HashMap<Id, Id>,
    /// Cuántos mensajes nuevos había al abrir (mientras llega el historial).
    pending_marker: HashMap<Id, i32>,
    pins_of: Option<Id>,
    /// Canal de cada mensaje que salió en fijados o en la búsqueda (para saltar a él).
    jump_index: HashMap<Id, Id>,
    screen_picks: Vec<ScreenPick>,
    fullscreen: bool,
    uploads: usize,
    hwnd: Option<isize>,
    m_pins: Rc<VecModel<MsgItem>>,
    m_search: Rc<VecModel<MsgItem>>,
    /// Buscador: lo buscado, el orden y cuántos resultados hay cargados.
    search: search::Search,
    m_sources: Rc<VecModel<SourceItem>>,
    // modelos de la interfaz
    m_guilds: Rc<VecModel<GuildItem>>,
    m_channels: Rc<VecModel<ChannelItem>>,
    m_voice: Rc<VecModel<VoiceChannelItem>>,
    m_msgs: Rc<VecModel<MsgItem>>,
    m_dms: Rc<VecModel<PersonItem>>,
    m_f_online: Rc<VecModel<PersonItem>>,
    m_f_all: Rc<VecModel<PersonItem>>,
    m_f_pending: Rc<VecModel<PersonItem>>,
    /// Amigos jugando o en una sala de voz (panel "Activo ahora").
    m_f_active: Rc<VecModel<PersonItem>>,
    m_mem_on: Rc<VecModel<PersonItem>>,
    m_mem_off: Rc<VecModel<PersonItem>>,
    m_tiles: Rc<VecModel<Tile>>,
    // v0.6
    adm: admin::Admin,
    // v0.7
    msgs7: msgs::Msgs,
    // v0.8
    v8: voice8::V8,
    // v0.9
    app9: app9::App9,
    // v0.9.2
    calls: calls::Calls,
    reads: reads::Reads,
    tray: tray::Tray,
    // v0.9.4
    prefs: prefs::Prefs,
    local94: local94::Local94,
    streamer: streamer::Streamer,
    goto: goto::Goto,
    dm_panel: dm_panel::DmPanel,
    notes: voice_notes::Notes,
    hotkeys: hotkeys::Hotkeys,
    anims: anim::Anims,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn model<T: Clone + 'static>() -> Rc<VecModel<T>> {
    Rc::new(VecModel::default())
}

pub fn init(
    ui: &AppWindow,
    tx: UnboundedSender<Cmd>,
    voice_tx: UnboundedSender<VoiceCmd>,
    video_tx: std::sync::mpsc::Sender<VideoCmd>,
    http: Http,
    cfg: Config,
) {
    // ¿Había sesión guardada? Se mira antes de nada: guardar la configuración
    // durante el arranque escribe el token de la sesión, que todavía está vacío
    let had_session = cfg.token.is_some();
    let mut s = State {
        ui: ui.as_weak(),
        tx,
        voice_tx,
        video_tx,
        http,
        noise: !cfg.noise_off,
        cfg,
        server: String::new(),
        token: None,
        me: None,
        my_status: Status::Online,
        guilds: Vec::new(),
        view: View::Home,
        current_dm: None,
        cur_channel: None,
        last_channel: HashMap::new(),
        cache: HashMap::new(),
        members: HashMap::new(),
        users: HashMap::new(),
        presence: HashMap::new(),
        friends: Vec::new(),
        dms: Vec::new(),
        unread: HashMap::new(),
        typing: HashMap::new(),
        typing_sent: None,
        reply_to: None,
        editing: None,
        call_after_open: None,
        images: RefCell::new(ImgCache::default()),
        refresh_timer: Timer::default(),
        toast_timer: Timer::default(),
        typing_timer: Timer::default(),
        ring_timer: Timer::default(),
        voice_members: HashMap::new(),
        speaking: HashSet::new(),
        my_voice: None,
        muted: false,
        deafened: false,
        mic_test: false,
        camera: false,
        screen: false,
        frames: HashMap::new(),
        ringing: None,
        viewer: None,
        read_marker: HashMap::new(),
        pending_marker: HashMap::new(),
        pins_of: None,
        jump_index: HashMap::new(),
        screen_picks: Vec::new(),
        fullscreen: false,
        uploads: 0,
        hwnd: None,
        m_pins: model(),
        m_search: model(),
        search: Default::default(),
        m_sources: model(),
        m_guilds: model(),
        m_channels: model(),
        m_voice: model(),
        m_msgs: model(),
        m_dms: model(),
        m_f_online: model(),
        m_f_all: model(),
        m_f_pending: model(),
        m_f_active: model(),
        m_mem_on: model(),
        m_mem_off: model(),
        m_tiles: model(),
        adm: admin::Admin::new(),
        msgs7: msgs::Msgs::new(),
        v8: voice8::V8::new(),
        app9: app9::App9::new(),
        calls: calls::Calls::new(),
        reads: reads::Reads::new(),
        tray: tray::Tray::new(),
        prefs: prefs::Prefs::new(),
        local94: local94::Local94::new(),
        streamer: streamer::Streamer::new(),
        goto: goto::Goto::default(),
        dm_panel: dm_panel::DmPanel::default(),
        notes: voice_notes::Notes::default(),
        hotkeys: hotkeys::Hotkeys::new(),
        anims: anim::Anims::new(),
    };
    s.adm.attach(ui);
    s.msgs7.attach(ui);
    s.v8.attach(ui, &s.cfg, &s.voice_tx);
    s.app9.attach(ui, &s.cfg);
    s.calls.attach(ui);
    s.reads.attach(ui);
    s.tray.attach(ui);
    s.prefs.attach(ui);
    s.local94.attach(ui, &s.cfg);
    s.streamer.attach(ui, &s.cfg);
    extras::Extras95::attach(ui, &s.cfg, had_session);
    s.mark_news_if_fresh(had_session);
    ui.global::<AppState>().set_guilds(ModelRc::from(s.m_guilds.clone()));
    ui.global::<AppState>().set_channels(ModelRc::from(s.m_channels.clone()));
    ui.global::<AppState>().set_voice_channels(ModelRc::from(s.m_voice.clone()));
    ui.global::<AppState>().set_messages(ModelRc::from(s.m_msgs.clone()));
    ui.global::<AppState>().set_dms(ModelRc::from(s.m_dms.clone()));
    ui.global::<AppState>().set_friends_online(ModelRc::from(s.m_f_online.clone()));
    ui.global::<AppState>().set_friends_all(ModelRc::from(s.m_f_all.clone()));
    ui.global::<AppState>().set_friends_pending(ModelRc::from(s.m_f_pending.clone()));
    ui.global::<AppState>().set_friends_active(ModelRc::from(s.m_f_active.clone()));
    ui.global::<AppState>().set_members_online(ModelRc::from(s.m_mem_on.clone()));
    ui.global::<AppState>().set_members_offline(ModelRc::from(s.m_mem_off.clone()));
    ui.global::<AppState>().set_tiles(ModelRc::from(s.m_tiles.clone()));
    ui.global::<AppState>().set_pins(ModelRc::from(s.m_pins.clone()));
    ui.global::<AppState>().set_search_results(ModelRc::from(s.m_search.clone()));
    let filters: Vec<SuggestItem> = proto::search::FILTERS
        .iter()
        .map(|(k, d)| SuggestItem { label: (*k).into(), detail: (*d).into(), ..Default::default() })
        .collect();
    ui.global::<AppState>().set_search_filters(ModelRc::new(VecModel::from(filters)));
    let history: Vec<SharedString> = s.cfg.recent_searches.iter().map(|q| q.as_str().into()).collect();
    ui.global::<AppState>().set_search_history(ModelRc::new(VecModel::from(history)));
    ui.global::<AppState>().set_sources(ModelRc::from(s.m_sources.clone()));
    ui.global::<AppState>().set_autosave(!s.cfg.no_autosave);
    ui.global::<AppState>().set_sounds_on(!s.cfg.no_sounds);
    ui.global::<AppState>().set_toasts_on(!s.cfg.no_toasts);
    for (u, g) in &s.cfg.volumes {
        let _ = s.voice_tx.send(VoiceCmd::SetVolume { user: *u as u32, gain: *g });
    }
    ui.global::<AppState>().set_noise_on(s.noise);
    ui.global::<AppState>().set_version(env!("CARGO_PKG_VERSION").into());
    let _ = s.voice_tx.send(VoiceCmd::SetNoise(s.noise));
    let _ = s.voice_tx.send(VoiceCmd::SetAgc(!s.cfg.no_agc));
    let _ = s.voice_tx.send(VoiceCmd::SetAec(!s.cfg.no_aec));
    ui.global::<crate::Prefs>().set_aec(!s.cfg.no_aec);
    ui.global::<crate::Prefs>().set_agc(!s.cfg.no_agc);
    s.fix_hands_free_output();
    crate::audio::set_preferred_output(s.cfg.output_device.clone());
    let _ = s.voice_tx.send(VoiceCmd::SetDevices { input: s.cfg.input_device.clone(), output: s.cfg.output_device.clone() });
    s.refresh_devices();
    s.apply_notify();
    s.start_hotkeys();
    s.render_games();
    STATE.with_borrow_mut(|st| *st = Some(s));
}

impl State {
    fn send(&self, m: ClientMsg) {
        let _ = self.tx.send(Cmd::Send(m));
    }

    fn me_id(&self) -> Option<Id> {
        self.me.as_ref().map(|u| u.id)
    }

    fn ui(&self) -> Option<AppWindow> {
        self.ui.upgrade()
    }

    fn save_config(&mut self) {
        self.cfg.server = Some(self.server.clone());
        self.cfg.token = self.token.clone();
        self.cfg.noise_off = !self.noise;
        config::save(&self.cfg);
        self.push_synced();
    }

    fn guild(&self, id: Id) -> Option<&Guild> {
        self.guilds.iter().find(|g| g.id == id)
    }

    fn channel_name(&self, id: Id) -> Option<(String, ChannelKind, Option<Id>)> {
        self.guilds
            .iter()
            .flat_map(|g| g.channels.iter().map(move |c| (g.id, c)))
            .find(|(_, c)| c.id == id)
            .map(|(g, c)| (c.name.clone(), c.kind, Some(g)))
            .or_else(|| {
                self.dms.iter().find(|d| d.channel_id == id).map(|d| match &d.group {
                    Some(g) => (self.group_title(g), ChannelKind::Dm, None),
                    None => (d.user.username.clone(), ChannelKind::Dm, None),
                })
            })
    }

    /// Canal de chat abierto ahora (texto de servidor o privado).
    fn chat_channel(&self) -> Option<Id> {
        match self.view {
            View::Home => self.current_dm,
            View::Guild(_) => self.cur_channel,
        }
    }

    fn user_status(&self, id: Id) -> Status {
        if Some(id) == self.me_id() {
            return if self.my_status == Status::Invisible { Status::Offline } else { self.my_status };
        }
        self.presence.get(&id).copied().unwrap_or(Status::Offline)
    }

    fn remember(&mut self, u: &User) {
        let entry = self.users.entry(u.id).or_insert_with(|| u.clone());
        // Algunos mensajes traen el usuario sin foto: no borrar lo que ya sabíamos
        entry.username = u.username.clone();
        if u.avatar.is_some() || !u.status_text.is_empty() {
            entry.avatar = u.avatar.clone();
            entry.status_text = u.status_text.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url("100.1.2.3:8720"), "ws://100.1.2.3:8720/ws");
        assert_eq!(normalize_url("chat.ejemplo.com"), "wss://chat.ejemplo.com/ws");
        assert_eq!(normalize_url("https://chat.ejemplo.com/"), "wss://chat.ejemplo.com/ws");
        assert_eq!(host_of("wss://chat.example.com/ws"), "chat.example.com");
        assert_eq!(host_of("ws://100.1.2.3:8720/ws"), "100.1.2.3");
    }

    #[test]
    fn initials_and_text() {
        assert_eq!(initial("los panas del barrio"), "LP");
        assert_eq!(initial("nico_7"), "N7");
        assert_eq!(typing_text(&["ana", "beto"]), "ana y beto están escribiendo…");
        assert_eq!(thumb_size(800, 600), (400.0, 300.0));
        assert_eq!(thumb_size(100, 50), (100.0, 50.0));
    }
}
