//! v0.9: temas, quedarse junto al reloj, arrancar con Windows, actualizaciones
//! solas, buscador rápido (Ctrl+K), cuenta (usuario, contraseña, 2 pasos,
//! sesiones) y bloquear.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use trokiu_proto::User;

use super::*;
use crate::{QsItem, Theme};

/// Temas en ui/theme.slint (`schemes`): Oscuro, Claro, Negro, Neón tropical, Bloques, Pandemia, Tormenta.
const THEMES: i32 = 7;

/// A dónde lleva cada resultado del buscador rápido.
#[derive(Clone, Copy)]
enum QsTarget {
    Channel(Id),
    Dm(Id),
    Friend(Id),
    Guild(Id),
}

pub(super) struct App9 {
    pub totp: bool,
    pub blocked: Vec<User>,
    qs: Vec<QsTarget>,
    /// Versión nueva publicada (si hay).
    update: Option<String>,
    update_timer: Timer,
    m_qs: Rc<VecModel<QsItem>>,
    m_blocked: Rc<VecModel<PersonItem>>,
}

impl App9 {
    pub fn new() -> Self {
        Self {
            totp: false,
            blocked: Vec::new(),
            qs: Vec::new(),
            update: None,
            update_timer: Timer::default(),
            m_qs: model(),
            m_blocked: model(),
        }
    }

    pub fn attach(&self, ui: &AppWindow, cfg: &Config) {
        ui.global::<AppState>().set_qs_items(ModelRc::from(self.m_qs.clone()));
        ui.global::<AppState>().set_blocked_list(ModelRc::from(self.m_blocked.clone()));
        ui.global::<Theme>().set_mode(cfg.theme.clamp(0, THEMES - 1));
        crate::notify::set_theme(cfg.theme);
        ui.global::<AppState>().set_close_to_tray(!cfg.no_close_to_tray);
        ui.global::<AppState>().set_autostart(!cfg.no_autostart);
        ui.global::<AppState>().set_start_minimized(cfg.start_minimized);
        // Arranca con Windows salvo que lo hayas apagado. Se escribe en cada inicio para que
        // la ruta siga bien tras actualizar; solo desde la copia instalada (no desde pruebas).
        if installed_copy() {
            let _ = winsys::set_autostart(!cfg.no_autostart, cfg.start_minimized);
        }
        // Buscar versión nueva cada 6 horas (la primera vez, al entrar)
        self.update_timer.start(TimerMode::Repeated, Duration::from_secs(6 * 3600), || {
            with(|s| s.check_update());
        });
    }
}

/// "0.10.2" > "0.9.5"
/// ¿Es la copia instalada? (el instalador deja el desinstalador al lado)
fn installed_copy() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("Desinstalar Trokiu.exe").exists()))
        .unwrap_or(false)
}

fn newer(remote: &str, local: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parse(remote) > parse(local)
}

/// Código QR (para la app de verificación) como imagen.
fn qr_image(text: &str) -> Image {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else { return Image::default() };
    let w = code.width();
    let quiet = 2;
    let scale = 4;
    let size = (w + quiet * 2) * scale;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    let px = buf.make_mut_slice();
    for p in px.iter_mut() {
        *p = Rgba8Pixel { r: 255, g: 255, b: 255, a: 255 };
    }
    let colors = code.to_colors();
    for y in 0..w {
        for x in 0..w {
            if colors[y * w + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let i = ((y + quiet) * scale + dy) * size + (x + quiet) * scale + dx;
                        px[i] = Rgba8Pixel { r: 0, g: 0, b: 0, a: 255 };
                    }
                }
            }
        }
    }
    Image::from_rgba8(buf)
}

impl State {
    // ---------- tema y Windows ----------

    pub fn set_theme(&mut self, mode: i32) {
        self.cfg.theme = mode.clamp(0, THEMES - 1);
        crate::notify::set_theme(self.cfg.theme);
        // Para que se escuche cómo suena el tema
        crate::notify::ding();
        self.save_config();
    }

    pub fn set_close_to_tray(&mut self, on: bool) {
        self.cfg.no_close_to_tray = !on;
        self.save_config();
    }

    pub fn close_to_tray(&self) -> bool {
        !self.cfg.no_close_to_tray
    }

    pub fn set_autostart(&mut self, on: bool) {
        match winsys::set_autostart(on, self.cfg.start_minimized) {
            Ok(()) => {
                self.cfg.no_autostart = !on;
                self.save_config();
            }
            Err(e) => {
                self.toast(e);
                if let Some(ui) = self.ui() {
                    ui.global::<AppState>().set_autostart(!self.cfg.no_autostart);
                }
            }
        }
    }

    pub fn set_start_minimized(&mut self, on: bool) {
        self.cfg.start_minimized = on;
        self.save_config();
        if !self.cfg.no_autostart {
            if let Err(e) = winsys::set_autostart(true, on) {
                self.toast(e);
            }
        }
    }

    // ---------- actualizaciones ----------

    pub(super) fn check_update(&mut self) {
        if !cfg!(windows) {
            return;
        }
        let base = self.http.base();
        std::thread::spawn(move || {
            let v = images::fetch_version(&base);
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    if let Some(v) = v.filter(|v| newer(v, env!("CARGO_PKG_VERSION"))) {
                        if let Some(ui) = s.ui() {
                            ui.global::<AppState>().set_update_version(v.as_str().into());
                        }
                        s.app9.update = Some(v);
                    }
                });
            });
        });
    }

    /// Baja el instalador nuevo, lo abre en silencio (vuelve a abrir Trokiu solo) y cierra esta.
    pub fn do_update(&mut self) {
        let (Some(_), Some(ui)) = (self.app9.update.clone(), self.ui()) else { return };
        ui.global::<AppState>().set_updating(true);
        let base = self.http.base();
        std::thread::spawn(move || {
            let dest = std::env::temp_dir().join("TrokiuSetup-nuevo.exe");
            let res = images::download_to(&base, "/download/TrokiuSetup.exe", &dest);
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| match res {
                    Ok(()) => match std::process::Command::new(&dest).arg("/S").spawn() {
                        Ok(_) => {
                            let _ = slint::quit_event_loop();
                        }
                        Err(e) => {
                            s.toast(format!("No se pudo abrir el instalador: {e}"));
                            if let Some(ui) = s.ui() {
                                ui.global::<AppState>().set_updating(false);
                            }
                        }
                    },
                    Err(e) => {
                        s.toast(e);
                        if let Some(ui) = s.ui() {
                            ui.global::<AppState>().set_updating(false);
                        }
                    }
                });
            });
        });
    }

    // ---------- buscador rápido (Ctrl+K) ----------

    pub fn toggle_quick(&mut self) {
        let Some(ui) = self.ui() else { return };
        if ui.global::<AppState>().get_qs_open() {
            ui.global::<AppState>().set_qs_open(false);
            return;
        }
        if self.me.is_none() {
            return;
        }
        ui.global::<AppState>().set_qs_query("".into());
        self.qs_search("");
        ui.global::<AppState>().set_qs_open(true);
    }

    pub fn qs_search(&mut self, q: &str) {
        let ql = q.trim().trim_start_matches(['#', '@']).to_lowercase();
        let hit = |s: &str| ql.is_empty() || s.to_lowercase().contains(&ql);
        let mut out: Vec<(QsItem, QsTarget, i32)> = Vec::new();
        // Puntaje: empieza igual > contiene; privados con mensajes recientes primero
        let score = |s: &str| if !ql.is_empty() && s.to_lowercase().starts_with(&ql) { 0 } else { 1 };
        for d in &self.dms {
            let name = match &d.group {
                Some(g) => self.group_title(g),
                None => d.user.username.clone(),
            };
            if hit(&name) {
                let detail = if d.group.is_some() { "grupo" } else { "mensaje privado" };
                out.push((QsItem { label: name.as_str().into(), detail: detail.into(), kind: 2 }, QsTarget::Dm(d.channel_id), score(&name)));
            }
        }
        for g in &self.guilds {
            if hit(&g.name) {
                out.push((QsItem { label: g.name.as_str().into(), detail: "servidor".into(), kind: 4 }, QsTarget::Guild(g.id), score(&g.name) + 1));
            }
            for c in g.channels.iter().filter(|c| matches!(c.kind, ChannelKind::Text | ChannelKind::Voice)) {
                if hit(&c.name) {
                    let kind = if c.kind == ChannelKind::Voice { 1 } else { 0 };
                    out.push((QsItem { label: c.name.as_str().into(), detail: g.name.as_str().into(), kind }, QsTarget::Channel(c.id), score(&c.name)));
                }
            }
        }
        for f in self.friends.iter().filter(|f| f.state == FriendState::Friend) {
            if !self.dms.iter().any(|d| d.group.is_none() && d.user.id == f.user.id) && hit(&f.user.username) {
                out.push((
                    QsItem { label: f.user.username.as_str().into(), detail: "amigo".into(), kind: 3 },
                    QsTarget::Friend(f.user.id),
                    score(&f.user.username) + 1,
                ));
            }
        }
        out.sort_by_key(|x| x.2);
        out.truncate(9);
        self.app9.qs = out.iter().map(|x| x.1).collect();
        self.app9.m_qs.set_vec(out.into_iter().map(|x| x.0).collect::<Vec<_>>());
    }

    pub fn qs_pick(&mut self, i: i32) {
        let Some(t) = self.app9.qs.get(i as usize).copied() else { return };
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_qs_open(false);
        }
        match t {
            QsTarget::Channel(c) => self.open_any(c),
            QsTarget::Dm(c) => {
                self.go_home();
                self.open_dm(Some(c));
            }
            QsTarget::Friend(u) => self.message_user(u),
            QsTarget::Guild(g) => self.open_guild(g),
        }
    }

    // ---------- cuenta ----------

    pub(super) fn on_account(&mut self, totp: bool, blocked: Vec<User>) {
        self.app9.totp = totp;
        for u in &blocked {
            self.remember(u);
        }
        self.app9.blocked = blocked;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_totp_on(totp);
            if totp {
                ui.global::<AppState>().set_totp_setup(false);
            }
            ui.global::<AppState>().set_totp_code("".into());
        }
        let items: Vec<PersonItem> = self.app9.blocked.iter().map(|u| {
            let mut p = self.person(u, Status::Offline, 0, 0, 0);
            p.status = -1;
            p.status_text = SharedString::new();
            p
        }).collect();
        self.app9.m_blocked.set_vec(items);
        self.refresh_messages(false);
    }

    pub(super) fn is_blocked(&self, user: Id) -> bool {
        self.app9.blocked.iter().any(|u| u.id == user)
    }

    pub fn change_username(&mut self) {
        let Some(ui) = self.ui() else { return };
        let (name, pass) = (ui.global::<AppState>().get_acc_user().trim().to_string(), ui.global::<AppState>().get_acc_pass().to_string());
        if let Err(e) = proto::clean_username(&name) {
            return self.toast(e.into());
        }
        if pass.is_empty() {
            return self.toast("Escribe tu contraseña para confirmar".into());
        }
        self.send(ClientMsg::ChangeUsername { username: name, password: pass });
        ui.global::<AppState>().set_acc_pass("".into());
    }

    pub fn change_password(&mut self) {
        let Some(ui) = self.ui() else { return };
        let (old, new, new2) = (ui.global::<AppState>().get_acc_old().to_string(), ui.global::<AppState>().get_acc_new().to_string(), ui.global::<AppState>().get_acc_new2().to_string());
        if new != new2 {
            return self.toast("Las dos contraseñas nuevas no son iguales".into());
        }
        if let Err(e) = proto::check_password(&new) {
            return self.toast(e.into());
        }
        self.send(ClientMsg::ChangePassword { old, new });
        ui.global::<AppState>().set_acc_old("".into());
        ui.global::<AppState>().set_acc_new("".into());
        ui.global::<AppState>().set_acc_new2("".into());
    }

    pub fn logout_others(&mut self) {
        self.send(ClientMsg::LogoutOthers);
    }

    pub fn totp_start(&mut self) {
        self.send(ClientMsg::TotpSetup);
    }

    pub(super) fn on_totp_secret(&mut self, secret: String, uri: String) {
        let Some(ui) = self.ui() else { return };
        // De a 4 letras para leerlo fácil
        let spaced: Vec<String> = secret.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect();
        ui.global::<AppState>().set_totp_secret(spaced.join(" ").into());
        ui.global::<AppState>().set_totp_qr(qr_image(&uri));
        ui.global::<AppState>().set_totp_code("".into());
        ui.global::<AppState>().set_totp_setup(true);
    }

    pub fn totp_confirm(&mut self) {
        let Some(ui) = self.ui() else { return };
        let code = ui.global::<AppState>().get_totp_code().trim().to_string();
        self.send(ClientMsg::TotpEnable { code });
    }

    pub fn totp_off(&mut self) {
        let Some(ui) = self.ui() else { return };
        let code = ui.global::<AppState>().get_totp_code().trim().to_string();
        self.send(ClientMsg::TotpDisable { code });
    }

    pub fn unblock(&mut self, user: Id) {
        self.send(ClientMsg::Block { user_id: user, on: false });
    }

    pub(super) fn block_user(&mut self, user: Id, on: bool) {
        self.send(ClientMsg::Block { user_id: user, on });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::newer("0.10.0", "0.9.5"));
        assert!(super::newer("1.0.0", "0.9.9"));
        assert!(!super::newer("0.9.0", "0.9.0"));
        assert!(!super::newer("0.8.9", "0.9.0"));
    }
}
