//! v0.9.4: conecta los botones de los ajustes nuevos (`Prefs`) con el estado.

use slint::ComponentHandle;

use crate::{AppWindow, Prefs, state};

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<Prefs>();
    // Datos y privacidad
    p.on_set_privacy(|dm, fr| {
        state::with(|s| s.set_privacy(dm, fr));
    });
    // Dispositivos
    p.on_ask_sessions(|| {
        state::with(|s| s.ask_sessions());
    });
    p.on_revoke_session(|id| {
        state::with(|s| s.revoke_session(id.to_string()));
    });
    // Perfil
    p.on_pick_banner(|| {
        state::with(|s| s.pick_banner());
    });
    p.on_clear_banner(|| {
        state::with(|s| s.clear_banner());
    });
    p.on_set_accent(|i| {
        state::with(|s| s.set_accent(i));
    });
    p.on_save_about(|| {
        state::with(|s| s.save_about());
    });
    p.on_about_edited(|| {
        state::with(|s| s.about_edited());
    });
    p.on_guild_changed(|i| {
        state::with(|s| s.guild_changed(i));
    });
    p.on_pick_guild_avatar(|| {
        state::with(|s| s.pick_guild_avatar());
    });
    p.on_clear_guild_avatar(|| {
        state::with(|s| s.clear_guild_avatar());
    });
    // Accesibilidad, hora y notificaciones
    p.on_set_chat_size(|px| {
        state::with(|s| s.set_chat_size(px));
    });
    p.on_set_role_colors(|on| {
        state::with(|s| s.set_role_colors(on));
    });
    p.on_set_reduce_motion(|on| {
        state::with(|s| s.set_reduce_motion(on));
    });
    p.on_set_clock_12(|on| {
        state::with(|s| s.set_clock_12(on));
    });
    p.on_set_sound(|i, on| {
        state::with(|s| s.set_sound(i, on));
    });
    p.on_set_taskbar(|badge, flash| {
        state::with(|s| s.set_taskbar(badge, flash));
    });
    // Atajos
    p.on_key_captured(|which, text, ctrl, shift, alt| {
        state::with(|s| s.key_captured(which, &text, ctrl, shift, alt));
    });
    p.on_key_clear(|which| {
        state::with(|s| s.key_clear(which));
    });
    // Modo streamer y juegos
    p.on_set_streamer(|which, on| {
        state::with(|s| s.set_streamer(which, on));
    });
    p.on_scan_running(|| {
        state::with(|s| s.scan_running());
    });
    p.on_add_game(|i, name| {
        state::with(|s| s.add_game(i, &name));
    });
    p.on_remove_game(|i| {
        state::with(|s| s.remove_game(i));
    });
    // Video y apariencia
    p.on_set_stream_quality(|q| {
        state::with(|s| s.set_stream_quality(q));
    });
    p.on_set_camera_quality(|q| {
        state::with(|s| s.set_camera_quality(q));
    });
    p.on_set_palette(|i| {
        state::with(|s| s.set_palette(i));
    });
    p.on_set_app_icon(|i| {
        state::with(|s| s.set_app_icon(i));
    });
}
