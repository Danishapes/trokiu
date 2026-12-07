//! Archivos: subir, pegar, abrir y guardar.

use super::*;

impl State {
    // ---------- archivos ----------

    pub fn attach_file(&mut self) {
        let paths = pick_files();
        if !paths.is_empty() {
            self.upload_paths(paths);
        }
    }

    /// Sube archivos al chat abierto, uno detrás de otro, mostrando el progreso,
    /// y los manda juntos en un mensaje (de a 10). El texto que tengas escrito va con el primero.
    pub fn upload_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let Some(channel_id) = self.chat_channel() else {
            return self.toast("Abre un chat para enviar archivos".into());
        };
        let (Some(token), Some(ui)) = (self.token.clone(), self.ui()) else { return };
        let text = ui.global::<AppState>().get_draft().to_string();
        let reply = self.reply_to.take();
        ui.global::<AppState>().set_draft("".into());
        ui.global::<AppState>().set_reply_active(false);
        ui.global::<AppState>().set_uploading(true);
        self.clear_suggestions();
        self.uploads += 1;
        let base = self.http.base();
        std::thread::spawn(move || {
            let total = paths.len();
            let mut ids: Vec<String> = Vec::new();
            let mut errors: Vec<String> = Vec::new();
            for (i, path) in paths.into_iter().enumerate() {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let label = if total > 1 { format!("Subiendo {name} ({}/{total})", i + 1) } else { format!("Subiendo {name}") };
                let last = std::cell::Cell::new(-1i32);
                let res = images::upload(&base, &token, &path, |sent, all| {
                    let pct = if all > 0 { (sent * 100 / all) as i32 } else { 0 };
                    if pct != last.get() {
                        last.set(pct);
                        let label = label.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            with(|s| {
                                if let Some(ui) = s.ui() {
                                    ui.global::<AppState>().set_upload_text(label.into());
                                    ui.global::<AppState>().set_upload_progress(pct as f32 / 100.0);
                                }
                            });
                        });
                    }
                });
                match res {
                    Ok(att) => ids.push(att.id),
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    let mut text = Some(text);
                    let mut reply = reply;
                    for chunk in ids.chunks(proto::MAX_ATTACHMENTS) {
                        s.send(ClientMsg::Send {
                            channel_id,
                            content: text.take().unwrap_or_default(),
                            reply_to: reply.take(),
                            attachment: chunk.first().cloned(),
                            attachments: chunk.to_vec(),
                        });
                    }
                    if let Some(e) = errors.first() {
                        s.toast(e.clone());
                    }
                    s.uploads = s.uploads.saturating_sub(1);
                    if s.uploads == 0 {
                        if let Some(ui) = s.ui() {
                            ui.global::<AppState>().set_uploading(false);
                            ui.global::<AppState>().set_upload_progress(0.0);
                        }
                    }
                });
            });
        });
    }

    /// Ctrl+V: si hay archivos o una imagen copiados, se envían. Devuelve si lo manejó.
    pub fn paste(&mut self) -> bool {
        if self.chat_channel().is_none() {
            return false;
        }
        let Some((files, image)) = clipboard_contents() else { return false };
        if !files.is_empty() {
            self.upload_paths(files);
            return true;
        }
        let Some((w, h, rgba)) = image else { return false };
        let (Some(token), Some(channel_id)) = (self.token.clone(), self.chat_channel()) else { return false };
        let base = self.http.base();
        let text = self.ui().map(|u| u.global::<AppState>().get_draft().to_string()).unwrap_or_default();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_draft("".into());
            ui.global::<AppState>().set_uploading(true);
            ui.global::<AppState>().set_upload_text("Enviando la imagen que pegaste".into());
            ui.global::<AppState>().set_upload_progress(0.3);
        }
        self.uploads += 1;
        std::thread::spawn(move || {
            let res = images::encode_png(w, h, rgba)
                .ok_or_else(|| "No se pudo leer la imagen copiada".to_string())
                .and_then(|png| images::upload_bytes(&base, &token, "imagen.png", png));
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.uploads = s.uploads.saturating_sub(1);
                    match res {
                        Ok(att) => s.send(ClientMsg::Send { channel_id, content: text, reply_to: None, attachment: Some(att.id), attachments: Vec::new() }),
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
        true
    }

    pub fn on_drop_hover(&mut self, on: bool) {
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_drop_hover(on);
        }
    }

    pub fn open_attachment(&mut self, message_id: Id) {
        self.open_attachment_at(message_id, 0);
    }

    /// Baja el archivo a tu carpeta (si no está) y luego lo abre o lo muestra.
    pub(super) fn download_then(&mut self, id: String, name: String, open: bool) {
        let base = self.http.base();
        let label = format!("Bajando {name}");
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_uploading(true);
            ui.global::<AppState>().set_upload_text(label.clone().into());
            ui.global::<AppState>().set_upload_progress(0.0);
        }
        self.uploads += 1;
        std::thread::spawn(move || {
            let last = std::cell::Cell::new(-1i32);
            let res = images::download(&base, &id, &name, |done, total| {
                let pct = if total > 0 { (done * 100 / total) as i32 } else { 0 };
                if pct != last.get() {
                    last.set(pct);
                    let label = label.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|s| {
                            if let Some(ui) = s.ui() {
                                ui.global::<AppState>().set_upload_text(label.into());
                                ui.global::<AppState>().set_upload_progress(pct as f32 / 100.0);
                            }
                        });
                    });
                }
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.uploads = s.uploads.saturating_sub(1);
                    if s.uploads == 0 {
                        if let Some(ui) = s.ui() {
                            ui.global::<AppState>().set_uploading(false);
                        }
                    }
                    match res {
                        Ok(path) => {
                            if open {
                                winsys::open(&path.to_string_lossy());
                            } else {
                                winsys::show_in_folder(&path);
                            }
                            s.refresh_messages(false);
                        }
                        Err(e) => s.toast(e),
                    }
                });
            });
        });
    }

    /// "Guardar" en el visor: queda en tu carpeta de Trokiu y se muestra en el Explorador.
    pub fn save_viewer(&mut self) {
        if let Some((id, name)) = self.viewer.clone() {
            self.download_then(id, name, false);
        }
    }

    pub fn open_folder(&mut self) {
        if let Some(dir) = images::files_dir() {
            let _ = std::fs::create_dir_all(&dir);
            winsys::open(&dir.to_string_lossy());
        }
    }

    pub fn clear_folder(&mut self) {
        let freed = images::clear_folder();
        self.toast(format!("Listo: se liberaron {}", images::human_size(freed)));
        self.settings_opened();
        self.refresh_messages(false);
    }

    pub fn set_autosave(&mut self, on: bool) {
        self.cfg.no_autosave = !on;
        self.save_config();
    }

    pub fn set_sounds(&mut self, on: bool) {
        self.cfg.no_sounds = !on;
        self.save_config();
        self.apply_notify();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_sounds_on(on);
        }
        if on {
            notify::ding();
        }
    }

    pub fn set_toasts(&mut self, on: bool) {
        self.cfg.no_toasts = !on;
        self.save_config();
    }

    pub fn settings_opened(&mut self) {
        self.refresh_devices();
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_folder_size(images::human_size(images::folder_size()).into());
        }
    }
}
