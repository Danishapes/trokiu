//! v0.9.4: modo streamer (a mano o solo con OBS abierto) y juegos registrados.

use super::*;
use crate::{GameItem, Prefs as PrefsUi};

/// Programas de transmisión que encienden el modo streamer solo.
const STREAM_APPS: &[&str] = &["obs64.exe", "obs32.exe", "obs.exe", "streamlabs obs.exe", "streamlabs desktop.exe", "xsplit.core.exe", "twitchstudio.exe"];

/// Programas que nunca son juegos (para no llenar la lista).
const NOT_GAMES: &[&str] = &[
    "trokiu.exe", "explorer.exe", "svchost.exe", "conhost.exe", "runtimebroker.exe", "searchhost.exe", "dllhost.exe",
    "ctfmon.exe", "sihost.exe", "taskhostw.exe", "textinputhost.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "applicationframehost.exe", "smartscreen.exe", "securityhealthsystray.exe",
    "msedgewebview2.exe", "steamwebhelper.exe", "nvcontainer.exe", "rtkauduservice64.exe", "widgets.exe",
    "phoneexperiencehost.exe", "lockapp.exe", "useroobebroker.exe", "crashpad_handler.exe",
];

fn exe_of(path: &str) -> String {
    path.to_lowercase().replace('/', "\\").rsplit('\\').next().unwrap_or("").to_string()
}

/// Lo que tienes abierto que podría ser un juego (uno por programa, sin los de Windows).
fn candidates(paths: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out: Vec<String> = paths
        .iter()
        .filter(|p| {
            let lower = p.to_lowercase();
            let exe = exe_of(p);
            !lower.starts_with("c:\\windows") && exe.ends_with(".exe") && !NOT_GAMES.contains(&exe.as_str()) && seen.insert(exe)
        })
        .cloned()
        .collect();
    out.sort_by_key(|p| exe_of(p));
    out
}

/// ¿A qué está jugando? Primero los juegos que agregaste a mano.
pub(super) fn detect_game(paths: &[String], custom: &[(String, String)]) -> Option<String> {
    for p in paths {
        let exe = exe_of(p);
        if let Some((_, name)) = custom.iter().find(|(e, _)| *e == exe) {
            return Some(name.clone());
        }
    }
    winsys::game_from_paths(paths)
}

pub(super) struct Streamer {
    /// Hay un programa de transmisión abierto.
    obs: bool,
    /// Lo apagaste aunque OBS siga abierto (vuelve a encenderse la próxima vez).
    dismissed: bool,
    timer: Timer,
    /// Lo último que se encontró abierto (para "Agregar un juego").
    running: Vec<String>,
}

impl Streamer {
    pub fn new() -> Self {
        Self { obs: false, dismissed: false, timer: Timer::default(), running: Vec::new() }
    }

    pub fn attach(&self, ui: &AppWindow, cfg: &Config) {
        let g = ui.global::<PrefsUi>();
        g.set_streamer_manual(cfg.streamer);
        g.set_streamer_on(cfg.streamer);
        g.set_streamer_auto(!cfg.no_streamer_auto);
        g.set_streamer_hide(!cfg.streamer_show_info);
        g.set_streamer_quiet(!cfg.streamer_sounds);
        // Cada 6 s: ¿está OBS abierto? (en otro hilo: no traba la ventana)
        self.timer.start(TimerMode::Repeated, Duration::from_secs(6), || {
            let auto = with(|s| !s.cfg.no_streamer_auto).unwrap_or(false);
            if auto {
                std::thread::spawn(|| {
                    let obs = winsys::running_exes().iter().any(|p| STREAM_APPS.contains(&exe_of(p).as_str()));
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|s| s.on_obs(obs));
                    });
                });
            }
        });
    }
}

impl State {
    // ---------- modo streamer ----------

    pub(super) fn streaming(&self) -> bool {
        self.cfg.streamer || (!self.cfg.no_streamer_auto && self.streamer.obs && !self.streamer.dismissed)
    }

    /// Esconder códigos de invitación.
    pub(super) fn streamer_hide(&self) -> bool {
        self.streaming() && !self.cfg.streamer_show_info
    }

    /// Sin sonidos ni avisos de Windows.
    pub(super) fn streamer_quiet(&self) -> bool {
        self.streaming() && !self.cfg.streamer_sounds
    }

    fn on_obs(&mut self, obs: bool) {
        if obs == self.streamer.obs {
            return;
        }
        let was = self.streaming();
        self.streamer.obs = obs;
        if !obs {
            self.streamer.dismissed = false;
        }
        self.render_streamer();
        if !was && self.streaming() {
            self.toast("Modo streamer encendido: se abrió un programa de transmisión".into());
        }
    }

    /// 0 a mano · 1 solo con OBS · 2 esconder datos · 3 sin sonidos · 4 apagar ahora
    pub fn set_streamer(&mut self, which: i32, on: bool) {
        match which {
            0 => {
                self.cfg.streamer = on;
                self.streamer.dismissed = !on && self.streamer.obs;
            }
            1 => self.cfg.no_streamer_auto = !on,
            2 => self.cfg.streamer_show_info = !on,
            3 => self.cfg.streamer_sounds = !on,
            _ => {
                self.cfg.streamer = false;
                self.streamer.dismissed = self.streamer.obs;
            }
        }
        self.save_config();
        self.render_streamer();
    }

    pub(super) fn toggle_streamer(&mut self) {
        if self.streaming() {
            self.set_streamer(4, false);
            self.toast("Modo streamer apagado".into());
        } else {
            self.set_streamer(0, true);
            self.toast("Modo streamer encendido".into());
        }
    }

    fn render_streamer(&self) {
        if let Some(ui) = self.ui() {
            let g = ui.global::<PrefsUi>();
            g.set_streamer_on(self.streaming());
            g.set_streamer_manual(self.cfg.streamer);
            g.set_streamer_auto(!self.cfg.no_streamer_auto);
            g.set_streamer_hide(!self.cfg.streamer_show_info);
            g.set_streamer_quiet(!self.cfg.streamer_sounds);
        }
        self.apply_notify();
        self.refresh_guild_header();
    }

    // ---------- juegos registrados ----------

    pub fn scan_running(&mut self) {
        std::thread::spawn(|| {
            let paths = winsys::running_exes();
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| s.on_running(paths));
            });
        });
    }

    fn on_running(&mut self, paths: Vec<String>) {
        let game = detect_game(&paths, &self.cfg.games);
        self.streamer.running = candidates(&paths);
        if let Some(ui) = self.ui() {
            let names: Vec<SharedString> = self
                .streamer
                .running
                .iter()
                .map(|p| {
                    let folder = p.replace('/', "\\").rsplit('\\').nth(1).unwrap_or("").to_string();
                    format!("{} — {folder}", exe_of(p)).into()
                })
                .collect();
            ui.global::<PrefsUi>().set_running(ModelRc::new(VecModel::from(names)));
            ui.global::<PrefsUi>().set_running_pick(0);
        }
        self.on_game(game);
        self.render_games();
    }

    pub fn add_game(&mut self, index: i32, name: &str) {
        let Some(path) = self.streamer.running.get(index.max(0) as usize) else { return };
        let exe = exe_of(path);
        let name = match name.trim() {
            "" => exe.trim_end_matches(".exe").to_string(),
            n => n.chars().take(60).collect(),
        };
        self.cfg.games.retain(|(e, _)| *e != exe);
        self.cfg.games.push((exe, name.clone()));
        self.save_config();
        self.toast(format!("Listo: Trokiu va a mostrar \"Jugando a {name}\""));
        self.render_games();
        self.scan_running();
    }

    pub fn remove_game(&mut self, index: i32) {
        if (0..self.cfg.games.len() as i32).contains(&index) {
            self.cfg.games.remove(index as usize);
            self.save_config();
            self.render_games();
        }
    }

    pub(super) fn render_games(&self) {
        let Some(ui) = self.ui() else { return };
        let playing = self.v8.my_game.clone().unwrap_or_default();
        let items: Vec<GameItem> = self
            .cfg
            .games
            .iter()
            .map(|(exe, name)| GameItem { name: name.as_str().into(), detail: exe.as_str().into(), custom: true, playing: *name == playing })
            .collect();
        ui.global::<PrefsUi>().set_games(ModelRc::new(VecModel::from(items)));
        ui.global::<PrefsUi>().set_playing(playing.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_games_first() {
        let paths = vec![r"D:\Juegos\Pana\pana.exe".to_string(), r"C:\Windows\explorer.exe".to_string()];
        let custom = vec![("pana.exe".to_string(), "Pana Kart".to_string())];
        assert_eq!(detect_game(&paths, &custom).as_deref(), Some("Pana Kart"));
        assert_eq!(detect_game(&paths, &[]), None);
        assert_eq!(candidates(&paths), vec![r"D:\Juegos\Pana\pana.exe".to_string()]);
    }
}
