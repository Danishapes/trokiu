//! Notas de voz en el chat: el botón del micrófono graba, se envía como un
//! archivo de audio y en el mensaje sale un reproductor. Los demás audios
//! (mp3, wav, ogg) también se reproducen ahí mismo.

use crate::voice_note::{self, Player, Recorder};

use super::*;

#[derive(Default)]
pub(super) struct Notes {
    recorder: Option<Recorder>,
    /// Canal y respuesta en los que se empezó a grabar.
    target: Option<(Id, Option<Id>)>,
    timer: Timer,
    player: Option<Player>,
    playing: Option<Id>,
}

impl State {
    pub fn start_recording(&mut self) {
        if self.notes.recorder.is_some() {
            return;
        }
        let Some(channel) = self.chat_channel() else { return };
        let rec = match Recorder::start(self.cfg.input_device.clone()) {
            Ok(r) => r,
            Err(e) => return self.toast(e),
        };
        self.stop_note();
        self.notes.recorder = Some(rec);
        self.notes.target = Some((channel, self.reply_to));
        if let Some(ui) = self.ui() {
            let st = ui.global::<AppState>();
            st.set_recording(true);
            st.set_rec_time("0:00".into());
            st.set_rec_level(0.0);
        }
        self.notes.timer.start(TimerMode::Repeated, Duration::from_millis(100), || {
            with(|s| s.recording_tick());
        });
    }

    fn recording_tick(&mut self) {
        let Some(p) = self.notes.recorder.as_ref().map(|r| r.progress()) else { return };
        if p.seconds >= voice_note::MAX_SECONDS as f32 {
            return self.stop_recording(true);
        }
        if let Some(ui) = self.ui() {
            let st = ui.global::<AppState>();
            st.set_rec_time(voice_note::clock(p.seconds as u32).into());
            st.set_rec_level(p.level);
        }
    }

    /// Termina la grabación: `send` la sube y la manda; si no, se descarta.
    pub fn stop_recording(&mut self, send: bool) {
        self.notes.timer.stop();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_recording(false);
        }
        let (Some(rec), Some((channel_id, reply))) = (self.notes.recorder.take(), self.notes.target.take()) else {
            return;
        };
        if !send {
            return;
        }
        let note = match rec.finish() {
            Ok(n) if n.seconds >= 1 => n,
            Ok(_) => return self.toast("La nota es muy corta".into()),
            Err(e) => return self.toast(e),
        };
        let Some(token) = self.token.clone() else { return };
        if reply.is_some() && self.reply_to == reply {
            self.reply_to = None;
            if let Some(ui) = self.ui() {
                ui.global::<AppState>().set_reply_active(false);
            }
        }
        let base = self.http.base();
        if let Some(ui) = self.ui() {
            let st = ui.global::<AppState>();
            st.set_uploading(true);
            st.set_upload_text("Enviando la nota de voz".into());
            st.set_upload_progress(0.5);
        }
        self.uploads += 1;
        std::thread::spawn(move || {
            let res = images::upload_bytes(&base, &token, &voice_note::file_name(note.seconds), note.ogg);
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.uploads = s.uploads.saturating_sub(1);
                    match res {
                        Ok(att) => s.send(ClientMsg::Send {
                            channel_id,
                            content: String::new(),
                            reply_to: reply,
                            attachment: Some(att.id),
                            attachments: Vec::new(),
                        }),
                        Err(e) => s.toast(e),
                    }
                    if s.uploads == 0 {
                        if let Some(ui) = s.ui() {
                            ui.global::<AppState>().set_uploading(false);
                        }
                    }
                });
            });
        });
    }

    /// Clic en reproducir/pausar el audio de un mensaje.
    pub fn play_note(&mut self, message_id: Id) {
        if self.notes.playing == Some(message_id) {
            return self.stop_note();
        }
        self.stop_note();
        let Some(a) = self.find_msg(message_id).and_then(|m| m.attachment.clone()) else { return };
        self.notes.playing = Some(message_id);
        self.show_note(message_id, 0.0);
        match images::local_path(&a.id, &a.name).filter(|p| p.exists()) {
            Some(path) => self.start_player(message_id, path),
            None => {
                // Se baja una vez (queda en tu carpeta) y suena
                let base = self.http.base();
                std::thread::spawn(move || {
                    let res = images::download(&base, &a.id, &a.name, |_, _| {});
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|s| {
                            if s.notes.playing != Some(message_id) {
                                return;
                            }
                            match res {
                                Ok(path) => s.start_player(message_id, path),
                                Err(e) => {
                                    s.stop_note();
                                    s.toast(e);
                                }
                            }
                        });
                    });
                });
            }
        }
    }

    fn start_player(&mut self, message_id: Id, path: std::path::PathBuf) {
        let player = voice_note::play(
            path,
            move |p| {
                let _ = slint::invoke_from_event_loop(move || {
                    with(|s| {
                        if s.notes.playing == Some(message_id) {
                            s.show_note(message_id, p);
                        }
                    });
                });
            },
            move |err| {
                let _ = slint::invoke_from_event_loop(move || {
                    with(|s| {
                        if s.notes.playing == Some(message_id) {
                            s.notes.player = None;
                            s.notes.playing = None;
                            s.show_note(-1, 0.0);
                        }
                        if let Some(e) = err {
                            s.toast(e);
                        }
                    });
                });
            },
        );
        self.notes.player = Some(player);
    }

    fn stop_note(&mut self) {
        self.notes.player = None;
        self.notes.playing = None;
        self.show_note(-1, 0.0);
    }

    fn show_note(&self, message_id: Id, progress: f32) {
        if let Some(ui) = self.ui() {
            let st = ui.global::<AppState>();
            st.set_note_playing(message_id as i32);
            st.set_note_progress(progress);
        }
    }
}
