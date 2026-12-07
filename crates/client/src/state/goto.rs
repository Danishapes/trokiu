//! Ir a un mensaje: desde la cita de una respuesta, la búsqueda o los fijados.
//! Si el mensaje es viejo y no está cargado, se piden páginas anteriores hasta
//! encontrarlo; después se lleva la lista hasta él y se ilumina un momento.

use super::*;

/// Páginas de historial que se piden como mucho buscando el mensaje (50 c/u).
const MAX_PAGES: u8 = 40;

#[derive(Default)]
pub(super) struct Goto {
    /// (canal, mensaje, páginas ya pedidas) mientras se busca en el historial.
    pending: Option<(Id, Id, u8)>,
    timer: Timer,
}

impl State {
    /// Clic en la cita de una respuesta.
    pub fn goto_message(&mut self, id: Id) {
        let Some(ch) = self.chat_channel() else { return };
        if id < 0 {
            return;
        }
        self.goto_in(ch, id);
    }

    /// Ir a un mensaje de un canal (que ya está abierto o se está abriendo).
    pub(super) fn goto_in(&mut self, channel: Id, id: Id) {
        self.goto.pending = Some((channel, id, 0));
        self.goto_try();
    }

    /// Se llama al pedirlo y cada vez que llega una página de historial.
    pub(super) fn goto_try(&mut self) {
        let Some((ch, id, pages)) = self.goto.pending else { return };
        if self.chat_channel() != Some(ch) {
            self.goto.pending = None;
            return;
        }
        let Some(c) = self.cache.get(&ch) else { return };
        if c.loading {
            return; // llega en un momento
        }
        if let Some(i) = c.msgs.iter().position(|m| m.id == id) {
            let n = c.msgs.len();
            self.goto.pending = None;
            self.show_goto(id, i, n);
        } else if c.has_more && pages < MAX_PAGES {
            self.goto.pending = Some((ch, id, pages + 1));
            self.load_older();
        } else {
            self.goto.pending = None;
            self.toast("Ese mensaje ya no está: lo borraron".into());
        }
    }

    fn show_goto(&mut self, id: Id, i: usize, n: usize) {
        let weak = self.ui.clone();
        // Un poco después de pintar la lista (abrir un canal la baja al final)
        self.goto.timer.start(TimerMode::SingleShot, Duration::from_millis(80), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.global::<AppState>().set_goto_id(-1);
            ui.invoke_scroll_to_row(i as i32, n as i32);
            ui.global::<AppState>().set_goto_id(id as i32);
            let weak = ui.as_weak();
            Timer::single_shot(Duration::from_millis(2200), move || {
                if let Some(ui) = weak.upgrade() {
                    if ui.global::<AppState>().get_goto_id() == id as i32 {
                        ui.global::<AppState>().set_goto_id(-1);
                    }
                }
            });
        });
    }
}
