//! Bandeja de archivos: lo que eliges, arrastras o pegas espera arriba de la caja
//! de texto hasta que envías. Ahí se puede quitar o marcar como spoiler.

use super::*;
use std::path::PathBuf;

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

pub(super) struct Tray {
    files: Vec<(PathBuf, bool)>,
    model: Rc<VecModel<TrayItem>>,
}

impl Tray {
    pub fn new() -> Self {
        Self { files: Vec::new(), model: model() }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<AppState>().set_tray(ModelRc::from(self.model.clone()));
    }
}

fn is_image(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXT.contains(&e.to_lowercase().as_str()))
}

impl State {
    pub(super) fn tray_add(&mut self, paths: Vec<PathBuf>) {
        if self.chat_channel().is_none() {
            return self.toast("Abre un chat para enviar archivos".into());
        }
        let room = proto::MAX_ATTACHMENTS.saturating_sub(self.tray.files.len());
        if paths.len() > room {
            self.toast(format!("Se pueden enviar hasta {} archivos por mensaje", proto::MAX_ATTACHMENTS));
        }
        for p in paths.into_iter().take(room) {
            if !self.tray.files.iter().any(|(x, _)| *x == p) {
                self.tray.files.push((p, false));
            }
        }
        self.refresh_tray();
        if let Some(ui) = self.ui() {
            ui.invoke_focus_composer();
        }
    }

    fn refresh_tray(&self) {
        let items: Vec<TrayItem> = self
            .tray
            .files
            .iter()
            .map(|(p, spoiler)| {
                let img = is_image(p);
                let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                TrayItem {
                    name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().into(),
                    size: images::human_size(size).into(),
                    image: if img { Image::load_from_path(p).unwrap_or_default() } else { Image::default() },
                    is_image: img,
                    spoiler: *spoiler,
                }
            })
            .collect();
        self.tray.model.set_vec(items);
    }

    pub fn tray_remove(&mut self, i: i32) {
        if (i as usize) < self.tray.files.len() {
            self.tray.files.remove(i as usize);
            self.refresh_tray();
        }
    }

    pub fn tray_spoiler(&mut self, i: i32) {
        if let Some(f) = self.tray.files.get_mut(i as usize) {
            f.1 = !f.1;
            self.refresh_tray();
        }
    }

    pub(super) fn tray_has_files(&self) -> bool {
        !self.tray.files.is_empty()
    }

    /// Enviar: sube lo de la bandeja con el texto escrito.
    pub(super) fn tray_send(&mut self) {
        let files = std::mem::take(&mut self.tray.files);
        self.refresh_tray();
        self.upload_now(files);
    }

    /// Al cambiar de chat la bandeja se vacía (los archivos eran para el otro).
    pub(super) fn tray_clear(&mut self) {
        if !self.tray.files.is_empty() {
            self.tray.files.clear();
            self.refresh_tray();
        }
    }
}
