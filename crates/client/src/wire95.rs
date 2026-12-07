//! v0.9.5: conecta los botones nuevos (ir al mensaje, novedades).

use slint::ComponentHandle;

use crate::{AppState, AppWindow, Extras, state};

pub fn wire(ui: &AppWindow) {
    let a = ui.global::<AppState>();
    // Clic en la cita de una respuesta
    a.on_goto_message(|id| {
        state::with(|s| s.goto_message(id as i64));
    });
    // v0.9.10: cancelación de eco
    ui.global::<crate::Prefs>().on_set_aec(|on| {
        state::with(|s| s.set_aec(on));
    });
    // v0.9.6: volumen automático del micrófono
    ui.global::<crate::Prefs>().on_set_agc(|on| {
        state::with(|s| s.set_agc(on));
    });
    // Ya viste las novedades de esta versión
    ui.global::<Extras>().on_news_seen(|| {
        state::with(|s| s.news_seen());
    });
}
