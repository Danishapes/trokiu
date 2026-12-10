//! Sala de voz y llamadas.

use super::*;

impl State {
    // ---------- voz ----------

    pub fn join_voice(&mut self, channel_id: Id) {
        let Some(ui) = self.ui() else { return };
        if self.my_voice == Some(channel_id) {
            ui.global::<AppState>().set_voice_view(true);
            return;
        }
        self.stop_ringing();
        if self.mic_test {
            self.mic_test = false;
            ui.global::<AppState>().set_mic_testing(false);
            let _ = self.voice_tx.send(VoiceCmd::MicTest(false));
        }
        if self.my_voice.is_some() {
            let _ = self.voice_tx.send(VoiceCmd::Stop);
            let _ = self.video_tx.send(VideoCmd::Left);
            self.camera = false;
            self.screen = false;
        }
        let name = self.channel_name(channel_id).map(|c| c.0).unwrap_or_default();
        let is_dm = matches!(self.channel_name(channel_id), Some((_, ChannelKind::Dm, _)));
        self.my_voice = Some(channel_id);
        self.send(ClientMsg::VoiceJoin { channel_id });
        // Privado o grupo sin nadie: suena "llamando…" hasta que contesten
        self.maybe_start_calling(channel_id);
        ui.global::<AppState>().set_in_voice(true);
        ui.global::<AppState>().set_voice_channel_name(if is_dm { format!("Llamada con {name}") } else { name }.into());
        ui.global::<AppState>().set_voice_status("conectando…".into());
        ui.global::<AppState>().set_camera_on(false);
        ui.global::<AppState>().set_screen_on(false);
        self.refresh_voice();
        self.refresh_tiles();
        self.refresh_sounds();
        self.refresh_call_panel();
        // El aviso de la llamada ya no necesita el botón "Unirse"
        if self.chat_channel() == Some(channel_id) {
            self.refresh_messages(false);
        }
    }

    pub fn leave_voice(&mut self) {
        if self.my_voice.is_some() {
            self.send(ClientMsg::VoiceLeave);
        }
        self.stop_voice_local();
    }

    pub(super) fn stop_voice_local(&mut self) {
        self.stop_calling();
        let was = self.my_voice;
        self.voice_left_cue();
        self.my_voice = None;
        let _ = self.voice_tx.send(VoiceCmd::Stop);
        let _ = self.video_tx.send(VideoCmd::Left);
        self.camera = false;
        self.screen = false;
        self.frames.clear();
        self.speaking.clear();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_in_voice(false);
            ui.global::<AppState>().set_voice_view(false);
            ui.global::<AppState>().set_camera_on(false);
            ui.global::<AppState>().set_screen_on(false);
        }
        self.refresh_voice();
        self.refresh_tiles();
        self.refresh_call_panel();
        if was.is_some() && self.chat_channel() == was {
            self.refresh_messages(false);
        }
    }

    pub fn toggle_mute(&mut self) {
        if self.deafened {
            self.deafened = false;
            self.muted = false;
        } else {
            self.muted = !self.muted;
        }
        self.apply_voice_prefs();
        self.mute_cue(self.muted || self.deafened);
    }

    pub fn toggle_deafen(&mut self) {
        self.deafened = !self.deafened;
        self.apply_voice_prefs();
        self.mute_cue(self.deafened);
    }

    pub(super) fn apply_voice_prefs(&self) {
        let _ = self.voice_tx.send(VoiceCmd::SetMuted(self.muted));
        let _ = self.voice_tx.send(VoiceCmd::SetDeafened(self.deafened));
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_voice_muted(self.muted || self.deafened);
            ui.global::<AppState>().set_voice_deafened(self.deafened);
        }
        if self.my_voice.is_some() {
            self.send(ClientMsg::VoiceSet { muted: self.muted, deafened: self.deafened });
        }
    }

    /// Volumen automático del micrófono (Ajustes → Voz y video).
    pub fn set_agc(&mut self, on: bool) {
        self.cfg.no_agc = !on;
        let _ = self.voice_tx.send(VoiceCmd::SetAgc(on));
        if let Some(ui) = self.ui() {
            ui.global::<crate::Prefs>().set_agc(on);
        }
        self.save_config();
    }

    /// Cancelación de eco (Ajustes → Voz y video).
    pub fn set_aec(&mut self, on: bool) {
        self.cfg.no_aec = !on;
        let _ = self.voice_tx.send(VoiceCmd::SetAec(on));
        if let Some(ui) = self.ui() {
            ui.global::<crate::Prefs>().set_aec(on);
        }
        self.save_config();
    }

    pub fn toggle_noise(&mut self) {
        self.noise = !self.noise;
        let _ = self.voice_tx.send(VoiceCmd::SetNoise(self.noise));
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_noise_on(self.noise);
        }
        self.save_config();
        self.toast(if self.noise { "Filtro de ruido activado".into() } else { "Filtro de ruido apagado".into() });
    }

    pub fn mic_test(&mut self) {
        if self.my_voice.is_some() {
            self.toast("Sal de la voz para probar el micrófono".into());
            return;
        }
        self.mic_test = !self.mic_test;
        let _ = self.voice_tx.send(VoiceCmd::MicTest(self.mic_test));
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_mic_testing(self.mic_test);
        }
    }

    pub fn toggle_camera(&mut self) {
        if self.my_voice.is_none() {
            return self.toast("Entra a una sala de voz o llamada para usar la cámara".into());
        }
        self.camera = !self.camera;
        let _ = self.video_tx.send(VideoCmd::Camera(self.camera));
        self.after_video_toggle();
    }

    pub fn toggle_screen(&mut self) {
        if self.my_voice.is_none() {
            return self.toast("Entra a una sala de voz o llamada para compartir pantalla".into());
        }
        if self.screen {
            self.screen = false;
            let _ = self.video_tx.send(VideoCmd::Screen(None));
            self.screen_audio(false);
            self.after_video_toggle();
            return;
        }
        // Elegir qué compartir: las miniaturas se preparan en otro hilo
        let Some(ui) = self.ui() else { return };
        self.m_sources.set_vec(Vec::new());
        ui.global::<AppState>().set_sources_loading(true);
        ui.global::<AppState>().set_source_picker(true);
        std::thread::spawn(|| {
            let list = video::list_sources();
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.screen_picks = list.iter().map(|x| x.pick).collect();
                    let items: Vec<SourceItem> = list
                        .into_iter()
                        .enumerate()
                        .map(|(i, x)| SourceItem {
                            index: i as i32,
                            title: x.title.into(),
                            detail: x.detail.into(),
                            thumb: Image::from_rgba8(x.thumb),
                            window: x.pick.window,
                        })
                        .collect();
                    s.m_sources.set_vec(items);
                    if let Some(ui) = s.ui() {
                        ui.global::<AppState>().set_sources_loading(false);
                    }
                });
            });
        });
    }

    pub(super) fn after_video_toggle(&mut self) {
        self.send(ClientMsg::VideoSet { camera: self.camera, screen: self.screen });
        let me = self.me_id().unwrap_or(0) as u32;
        if !self.camera {
            self.frames.remove(&(me, 0));
        }
        if !self.screen {
            self.frames.remove(&(me, 1));
        }
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_camera_on(self.camera);
            ui.global::<AppState>().set_screen_on(self.screen);
            if self.camera || self.screen {
                ui.global::<AppState>().set_voice_view(true);
            }
        }
        self.refresh_tiles();
    }

    pub fn set_input_device(&mut self, name: &str) {
        self.cfg.input_device = (name != audio::DEFAULT_DEVICE).then(|| name.to_owned());
        self.apply_devices();
    }

    pub fn set_output_device(&mut self, name: &str) {
        self.cfg.output_device = (name != audio::DEFAULT_DEVICE).then(|| name.to_owned());
        self.apply_devices();
    }

    pub(super) fn apply_devices(&mut self) {
        audio::set_preferred_output(self.cfg.output_device.clone());
        let _ = self.voice_tx.send(VoiceCmd::SetDevices {
            input: self.cfg.input_device.clone(),
            output: self.cfg.output_device.clone(),
        });
        self.save_config();
        self.show_device_hint();
    }

    /// La salida de manos libres del bluetooth con un micrófono que no es el
    /// del bluetooth calla el juego y todo lo demás sin ganar nada: se vuelve
    /// al predeterminado de Windows, que es el modo estéreo.
    pub(super) fn fix_hands_free_output(&mut self) {
        let out_hf = self.cfg.output_device.as_deref().is_some_and(audio::is_hands_free);
        let mic = audio::resolved_name(self.cfg.input_device.as_deref(), true);
        if out_hf && !mic.as_deref().is_some_and(audio::is_hands_free) {
            self.cfg.output_device = None;
            self.save_config();
        }
    }

    fn show_device_hint(&self) {
        let Some(ui) = self.ui() else { return };
        let mic = audio::resolved_name(self.cfg.input_device.as_deref(), true);
        let out = audio::resolved_name(self.cfg.output_device.as_deref(), false);
        ui.global::<crate::Prefs>().set_device_hint(audio::device_hint(mic.as_deref(), out.as_deref()).into());
    }

    pub(super) fn refresh_devices(&self) {
        self.show_device_hint();
        let Some(ui) = self.ui() else { return };
        let ins: Vec<SharedString> = audio::list_inputs().into_iter().map(Into::into).collect();
        let outs: Vec<SharedString> = audio::list_outputs().into_iter().map(Into::into).collect();
        ui.global::<AppState>().set_input_devices(ModelRc::new(VecModel::from(ins)));
        ui.global::<AppState>().set_output_devices(ModelRc::new(VecModel::from(outs)));
        ui.global::<AppState>().set_input_device(self.cfg.input_device.clone().unwrap_or_else(|| audio::DEFAULT_DEVICE.into()).into());
        ui.global::<AppState>().set_output_device(self.cfg.output_device.clone().unwrap_or_else(|| audio::DEFAULT_DEVICE.into()).into());
    }

    // llamadas entrantes
    pub(super) fn start_ringing(&mut self, channel_id: Id, from: User) {
        self.ringing = Some((channel_id, from.clone()));
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_caller(self.person(&from, self.user_status(from.id), 0, channel_id, 0));
            ui.global::<AppState>().set_ringing(true);
            notify::flash(&ui);
        }
        notify::ring();
        self.ring_timer.start(TimerMode::Repeated, Duration::from_millis(2200), || {
            notify::ring();
        });
        // Si nadie contesta en 40 s, deja de sonar
        Timer::single_shot(Duration::from_secs(40), move || {
            with(|s| {
                if s.ringing.as_ref().is_some_and(|r| r.0 == channel_id) {
                    s.stop_ringing();
                }
            });
        });
    }

    pub(super) fn stop_ringing(&mut self) {
        self.ringing = None;
        self.ring_timer.stop();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_ringing(false);
        }
    }

    pub fn accept_call(&mut self) {
        let Some((ch, _)) = self.ringing.clone() else { return };
        self.stop_ringing();
        self.open_dm(Some(ch));
        self.join_voice(ch);
    }

    pub fn decline_call(&mut self) {
        let Some((ch, _)) = self.ringing.clone() else { return };
        self.stop_ringing();
        self.send(ClientMsg::CallDecline { channel_id: ch });
    }

    pub fn on_voice_event(&mut self, ev: VoiceEvent) {
        let Some(ui) = self.ui() else { return };
        match ev {
            VoiceEvent::Speaking { user, on } => {
                let id = user as Id;
                let changed = if on { self.speaking.insert(id) } else { self.speaking.remove(&id) };
                if changed {
                    self.refresh_voice();
                    self.refresh_tiles();
                    self.refresh_call_panel();
                }
            }
            VoiceEvent::Status(s) => {
                if self.mic_test {
                    self.toast(s);
                } else {
                    ui.global::<AppState>().set_voice_status(s.into());
                }
            }
            VoiceEvent::Error(e) => self.toast(e),
            VoiceEvent::Level(l) => ui.global::<AppState>().set_mic_level(l),
            VoiceEvent::Stopped => {
                if self.mic_test {
                    self.mic_test = false;
                    ui.global::<AppState>().set_mic_testing(false);
                }
            }
        }
    }

    pub fn on_video_event(&mut self, ev: VideoEvent) {
        match ev {
            VideoEvent::Frames => {
                let frames = crate::video::take_frames();
                if self.my_voice.is_none() {
                    return;
                }
                let mut rebuild = false;
                for ((user, stream), buf) in frames {
                    let img = Image::from_rgba8(buf);
                    self.frames.insert((user, stream), img.clone());
                    // Solo se cambia la imagen del cuadro; rehacer todo el mosaico
                    // en cada imagen era lento
                    rebuild |= !self.set_tile_frame(user, stream, img);
                }
                if rebuild {
                    self.refresh_tiles();
                }
            }
            VideoEvent::NeedKeyframe { user } => {
                self.send(ClientMsg::VideoKeyframe { user_id: user as Id });
            }
            VideoEvent::Stopped { camera, screen } => {
                // La cámara o la pantalla se cerraron solas (error o ventana cerrada)
                if camera && self.camera {
                    self.camera = false;
                }
                if screen && self.screen {
                    self.screen = false;
                }
                self.after_video_toggle();
            }
            VideoEvent::Error(e) => self.toast(e),
        }
    }
}
