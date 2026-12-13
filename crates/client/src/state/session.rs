//! Sesión: entrar, volver a entrar y salir.

use super::*;

impl State {
    // ---------- sesión ----------

    pub fn login(&mut self, server: String, username: String, password: String, register: bool) {
        let Some(ui) = self.ui() else { return };
        if register {
            if let Err(e) = proto::clean_username(&username).and(proto::check_password(&password)) {
                ui.global::<AppState>().set_status(e.into());
                return;
            }
        } else if username.trim().is_empty() || password.is_empty() {
            ui.global::<AppState>().set_status("Escribe tu usuario y contraseña".into());
            return;
        }
        self.server = normalize_url(&server);
        self.http.set_server(&self.server);
        ui.global::<AppState>().set_server(self.server.as_str().into());
        ui.global::<AppState>().set_status("".into());
        ui.global::<AppState>().set_busy(true);
        let first = if register {
            ClientMsg::Register { username, password, device: crate::net::device_name() }
        } else {
            let totp = ui.global::<AppState>().get_need_code().then(|| ui.global::<AppState>().get_login_code().trim().to_string()).filter(|c| !c.is_empty());
            ClientMsg::Login { username, password, totp, device: crate::net::device_name() }
        };
        let _ = self.tx.send(Cmd::Connect { url: self.server.clone(), first });
    }

    pub fn resume(&mut self, server: String, token: String) {
        let Some(ui) = self.ui() else { return };
        self.server = normalize_url(&server);
        self.http.set_server(&self.server);
        ui.global::<AppState>().set_busy(true);
        ui.global::<AppState>().set_resuming(true);
        ui.global::<AppState>().set_status("".into());
        self.token = Some(token.clone());
        let _ = self.tx.send(Cmd::Connect { url: self.server.clone(), first: ClientMsg::Resume { token, device: crate::net::device_name() } });
    }

    /// Botón "Reintentar" de la pantalla de arranque.
    pub fn retry_resume(&mut self) {
        if let Some(token) = self.token.clone() {
            self.resume(self.server.clone(), token);
        }
    }

    pub fn logout(&mut self) {
        let _ = self.tx.send(Cmd::Disconnect);
        self.token = None;
        self.save_config();
        self.reset("");
    }

    pub(super) fn reset(&mut self, status: &str) {
        self.stop_voice_local();
        if self.mic_test {
            self.mic_test = false;
            let _ = self.voice_tx.send(VoiceCmd::MicTest(false));
        }
        self.stop_ringing();
        self.me = None;
        self.guilds.clear();
        self.cache.clear();
        self.members.clear();
        self.friends.clear();
        self.dms.clear();
        self.unread.clear();
        self.typing.clear();
        self.voice_members.clear();
        self.view = View::Home;
        self.current_dm = None;
        self.cur_channel = None;
        for m in [&self.m_dms, &self.m_f_online, &self.m_f_all, &self.m_f_pending, &self.m_f_active, &self.m_mem_on, &self.m_mem_off] {
            m.set_vec(Vec::new());
        }
        self.m_guilds.set_vec(Vec::new());
        self.m_channels.set_vec(Vec::new());
        self.m_voice.set_vec(Vec::new());
        self.m_msgs.set_vec(Vec::new());
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_logged_in(false);
            ui.global::<AppState>().set_resuming(false);
            ui.global::<AppState>().set_busy(false);
            ui.global::<AppState>().set_online(true);
            ui.global::<AppState>().set_status(status.into());
            ui.global::<AppState>().set_view(0);
            ui.global::<AppState>().set_chat_kind(0);
            ui.global::<AppState>().set_typing_text("".into());
            ui.global::<AppState>().set_mic_testing(false);
        }
    }
}
