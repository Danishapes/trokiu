#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

slint::include_modules!();

mod audio;
mod changelog;
mod clip;
mod config;
mod echo;
mod echo_ref;
mod ogg_opus;
mod voice_note;
mod emoji;
mod images;
mod loopback;
mod markdown;
mod net;
mod notify;
mod state;
mod theme_sounds;
mod tray;
mod video;
mod voice;
mod voice_dsp;
mod winsys;
mod wire94;
mod wire95;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use slint::winit_030::{
    EventResult, WinitWindowAccessor,
    winit::{
        event::{ElementState, WindowEvent},
        keyboard::{Key, ModifiersState, NamedKey},
    },
};

/// Servidor por defecto. Se elige al compilar: `TROKIU_SERVER=wss://chat.midominio.com/ws`
/// (sin eso, uno local para probar). Quien use la app puede escribir otro al entrar.
const DEFAULT_SERVER: &str = match option_env!("TROKIU_SERVER") {
    Some(s) => s,
    None => "ws://127.0.0.1:8720/ws",
};

/// Direcciones viejas que se cambian solas por la actual (se pasan al compilar,
/// separadas por comas, en `TROKIU_OLD_SERVERS`).
const OLD_SERVERS_RAW: &str = match option_env!("TROKIU_OLD_SERVERS") {
    Some(s) => s,
    None => "",
};

/// Ejecuta algo sobre el estado desde cualquier hilo.
fn post(f: impl FnOnce(&mut state::State) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        state::with(f);
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    winsys::init();

    let ui = AppWindow::new()?;
    let cfg = config::load();

    // Hilos: red (chat), voz, video e imágenes. Los paquetes de voz y video que
    // llegan por el WebSocket van directo a su motor, sin pasar por la interfaz.
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let (voice_tx, voice_rx) = tokio::sync::mpsc::unbounded_channel();
    let (video_tx, video_rx) = std::sync::mpsc::channel();
    let voice_from_net = voice_tx.clone();
    net::spawn(
        rx,
        |ev| post(move |s| s.on_event(ev)),
        move |pkt| {
            let _ = voice_from_net.send(voice::VoiceCmd::Packet(pkt));
        },
    );
    let video_from_voice = video_tx.clone();
    voice::spawn(
        voice_rx,
        tx.clone(),
        |ev| post(move |s| s.on_voice_event(ev)),
        Box::new(move |sender, body| {
            let _ = video_from_voice.send(video::VideoCmd::Packet(sender, body));
        }),
    );
    video::spawn(video_rx, voice_tx.clone(), |ev| post(move |s| s.on_video_event(ev)));
    let http = images::spawn(|loaded| post(move |s| s.on_image(loaded)));

    let server = cfg
        .server
        .clone()
        .filter(|s| !OLD_SERVERS_RAW.split(',').any(|o| !o.is_empty() && o == s.as_str()))
        .unwrap_or_else(|| DEFAULT_SERVER.into());
    let token = cfg.token.clone();
    state::init(&ui, tx, voice_tx, video_tx, http, cfg);
    ui.global::<AppState>().set_server(server.as_str().into());
    if let Some(token) = token {
        state::with(|s| s.resume(server, token));
    }

    // Al volver a la ventana, lo que tienes abierto queda leído
    let was_focused = Rc::new(Cell::new(true));
    let weak = ui.as_weak();
    let focus_timer = slint::Timer::default();
    focus_timer.start(slint::TimerMode::Repeated, Duration::from_millis(800), move || {
        if let Some(ui) = weak.upgrade() {
            let f = notify::focused(&ui);
            if f && !was_focused.get() {
                state::with(|s| s.on_focus());
            }
            was_focused.set(f);
        }
    });

    ui.global::<AppState>().on_login(|srv, user, pass, register| {
        state::with(|s| s.login(srv.into(), user.into(), pass.into(), register));
    });
    ui.global::<AppState>().on_logout(|| {
        state::with(|s| s.logout());
    });
    ui.global::<AppState>().on_retry_resume(|| {
        state::with(|s| s.retry_resume());
    });
    ui.global::<AppState>().on_go_home(|| {
        state::with(|s| s.go_home());
    });
    ui.global::<AppState>().on_select_guild(|id| {
        state::with(|s| s.open_guild(id as i64));
    });
    ui.global::<AppState>().on_select_channel(|id| {
        state::with(|s| s.select_channel(Some(id as i64)));
    });
    ui.global::<AppState>().on_select_dm(|ch| {
        state::with(|s| s.open_dm((ch >= 0).then_some(ch as i64)));
    });
    ui.global::<AppState>().on_set_home_tab(|_| {});
    ui.global::<AppState>().on_send_message(|text| {
        state::with(|s| s.send_message(&text));
    });
    ui.global::<AppState>().on_typing(|| {
        state::with(|s| s.typing());
    });
    ui.global::<AppState>().on_delete_message(|id| {
        state::with(|s| s.delete_message(id as i64));
    });
    ui.global::<AppState>().on_start_edit(|id| {
        state::with(|s| s.start_edit(id as i64));
    });
    ui.global::<AppState>().on_edit_last(|| {
        state::with(|s| s.edit_last());
    });
    ui.global::<AppState>().on_new_bar_jump(|| {
        state::with(|s| s.new_bar_jump());
    });
    ui.global::<AppState>().on_new_bar_dismiss(|| {
        state::with(|s| s.new_bar_dismiss());
    });
    ui.global::<AppState>().on_tray_remove(|i| {
        state::with(|s| s.tray_remove(i));
    });
    ui.global::<AppState>().on_tray_spoiler(|i| {
        state::with(|s| s.tray_spoiler(i));
    });
    ui.global::<AppState>().on_start_reply(|id| {
        state::with(|s| s.start_reply(id as i64));
    });
    ui.global::<AppState>().on_cancel_compose(|| {
        state::with(|s| s.cancel_compose());
    });
    ui.global::<AppState>().on_react(|id, emoji| {
        state::with(|s| s.react(id as i64, &emoji));
    });
    ui.global::<AppState>().on_attach_file(|| {
        state::with(|s| s.attach_file());
    });
    ui.global::<AppState>().on_start_recording(|| {
        state::with(|s| s.start_recording());
    });
    ui.global::<AppState>().on_stop_recording(|send| {
        state::with(|s| s.stop_recording(send));
    });
    ui.global::<AppState>().on_play_note(|id| {
        state::with(|s| s.play_note(id as i64));
    });
    ui.global::<AppState>().on_open_attachment(|id| {
        state::with(|s| s.open_attachment(id as i64));
    });
    ui.global::<AppState>().on_save_file(|| {
        state::with(|s| s.save_viewer());
    });
    ui.global::<AppState>().on_load_older(|| {
        state::with(|s| s.load_older());
    });
    ui.global::<AppState>().on_friend_add(|name| {
        state::with(|s| s.friend_add(&name));
    });
    ui.global::<AppState>().on_friend_accept(|id| {
        state::with(|s| s.friend_accept(id as i64));
    });
    ui.global::<AppState>().on_friend_remove(|id| {
        state::with(|s| s.friend_remove(id as i64));
    });
    ui.global::<AppState>().on_friend_message(|id| {
        state::with(|s| s.message_user(id as i64));
    });
    ui.global::<AppState>().on_friend_call(|id| {
        state::with(|s| s.call_user(id as i64));
    });
    ui.global::<AppState>().on_create_guild(|name| {
        state::with(|s| s.create_guild(&name));
    });
    ui.global::<AppState>().on_join_guild(|code| {
        state::with(|s| s.join_guild(&code));
    });
    ui.global::<AppState>().on_create_channel(|name, voice| {
        state::with(|s| s.create_channel(&name, voice));
    });
    ui.global::<AppState>().on_rename_guild(|name| {
        state::with(|s| s.rename_guild(&name));
    });
    ui.global::<AppState>().on_new_invite(|| {
        state::with(|s| s.new_invite());
    });
    ui.global::<AppState>().on_copy_invite(|| {
        state::with(|s| s.copy_invite());
    });
    ui.global::<AppState>().on_delete_channel(|id| {
        state::with(|s| s.delete_channel(id as i64));
    });
    ui.global::<AppState>().on_leave_guild(|| {
        state::with(|s| s.leave_guild());
    });
    ui.global::<AppState>().on_delete_guild(|| {
        state::with(|s| s.delete_guild());
    });
    ui.global::<AppState>().on_kick(|id| {
        state::with(|s| s.kick(id as i64));
    });
    ui.global::<AppState>().on_set_status(|st| {
        state::with(|s| s.set_status(st));
    });
    ui.global::<AppState>().on_save_profile(|text| {
        state::with(|s| s.save_profile(&text));
    });
    ui.global::<AppState>().on_change_avatar(|| {
        state::with(|s| s.change_avatar());
    });
    ui.global::<AppState>().on_join_voice(|id| {
        state::with(|s| s.join_voice(id as i64));
    });
    ui.global::<AppState>().on_voice_leave(|| {
        state::with(|s| s.leave_voice());
    });
    ui.global::<AppState>().on_toggle_mute(|| {
        state::with(|s| s.toggle_mute());
    });
    ui.global::<AppState>().on_toggle_deafen(|| {
        state::with(|s| s.toggle_deafen());
    });
    ui.global::<AppState>().on_toggle_noise(|| {
        state::with(|s| s.toggle_noise());
    });
    ui.global::<AppState>().on_toggle_camera(|| {
        state::with(|s| s.toggle_camera());
    });
    ui.global::<AppState>().on_toggle_screen(|| {
        state::with(|s| s.toggle_screen());
    });
    ui.global::<AppState>().on_mic_test(|| {
        state::with(|s| s.mic_test());
    });
    ui.global::<AppState>().on_call_dm(|| {
        state::with(|s| s.call_current_dm());
    });
    ui.global::<AppState>().on_accept_call(|| {
        state::with(|s| s.accept_call());
    });
    ui.global::<AppState>().on_decline_call(|| {
        state::with(|s| s.decline_call());
    });
    ui.global::<AppState>().on_set_input_device(|name| {
        state::with(|s| s.set_input_device(&name));
    });
    ui.global::<AppState>().on_set_output_device(|name| {
        state::with(|s| s.set_output_device(&name));
    });

    // ---- v0.5 ----
    ui.global::<AppState>().on_copy_message(|id| {
        state::with(|s| s.copy_message(id as i64));
    });
    ui.global::<AppState>().on_pin_message(|id| {
        state::with(|s| s.pin_message(id as i64));
    });
    ui.global::<AppState>().on_open_link(|url| {
        state::with(|s| s.open_link(&url));
    });
    ui.global::<AppState>().on_message_profile(|id| {
        state::with(|s| s.message_profile(id as i64));
    });
    ui.global::<AppState>().on_show_profile(|id| {
        state::with(|s| s.show_profile(id as i64));
    });
    ui.global::<AppState>().on_channel_mark_read(|id| {
        state::with(|s| s.channel_mark_read(id as i64));
    });
    ui.global::<AppState>().on_channel_toggle_mute(|id| {
        state::with(|s| s.channel_toggle_mute(id as i64));
    });
    ui.global::<AppState>().on_rename_channel(|id, name| {
        state::with(|s| s.rename_channel(id as i64, &name));
    });
    ui.global::<AppState>().on_set_guild_notify(|level| {
        state::with(|s| s.set_guild_notify(level));
    });
    ui.global::<AppState>().on_change_guild_icon(|| {
        state::with(|s| s.change_guild_icon());
    });
    ui.global::<AppState>().on_change_guild_image(|w| {
        state::with(|s| s.change_guild_image(w));
    });
    ui.global::<AppState>().on_remove_guild_image(|w| {
        state::with(|s| s.remove_guild_image(w));
    });
    ui.global::<AppState>().on_save_guild_overview(|name, desc| {
        state::with(|s| s.save_guild_overview(&name, &desc));
    });
    ui.global::<AppState>().on_change_group_icon(|| {
        state::with(|s| s.change_group_icon());
    });
    ui.global::<AppState>().on_remove_group_icon(|| {
        state::with(|s| s.remove_group_icon());
    });
    ui.global::<AppState>().on_open_pins(|| {
        state::with(|s| s.open_pins());
    });
    ui.global::<AppState>().on_run_search(|q| {
        state::with(|s| s.run_search(&q));
    });
    ui.global::<AppState>().on_search_set_order(|o| {
        state::with(|s| s.search_order(o));
    });
    ui.global::<AppState>().on_search_load_more(|| {
        state::with(|s| s.search_more());
    });
    ui.global::<AppState>().on_search_history_clear(|| {
        state::with(|s| s.search_history_clear());
    });
    ui.global::<AppState>().on_jump_to(|id| {
        state::with(|s| s.jump_to(id as i64));
    });
    ui.global::<AppState>().on_pick_source(|i| {
        state::with(|s| s.pick_source(i));
    });
    ui.global::<AppState>().on_open_volume(|id| {
        state::with(|s| s.open_volume(id as i64));
    });
    ui.global::<AppState>().on_set_user_volume(|id, v| {
        state::with(|s| s.set_user_volume(id as i64, v));
    });
    ui.global::<AppState>().on_toggle_fullscreen(|| {
        state::with(|s| s.toggle_fullscreen());
    });
    ui.global::<AppState>().on_open_folder(|| {
        state::with(|s| s.open_folder());
    });
    ui.global::<AppState>().on_clear_folder(|| {
        state::with(|s| s.clear_folder());
    });
    ui.global::<AppState>().on_set_autosave(|on| {
        state::with(|s| s.set_autosave(on));
    });
    ui.global::<AppState>().on_set_sounds(|on| {
        state::with(|s| s.set_sounds(on));
    });
    ui.global::<AppState>().on_set_toasts(|on| {
        state::with(|s| s.set_toasts(on));
    });
    ui.global::<AppState>().on_settings_opened(|| {
        state::with(|s| s.settings_opened());
    });

    // ---- v0.6: menús, roles, ajustes del servidor y canales ----
    ui.global::<AppState>().on_open_ctx(|kind, id, x, y| {
        state::with(|s| s.open_ctx(&kind, id as i64, x, y));
    });
    ui.global::<AppState>().on_ctx_pick(|action| {
        state::with(|s| s.ctx_pick(&action));
    });
    ui.global::<AppState>().on_prompt_submit(|v| {
        state::with(|s| s.prompt_submit(&v));
    });
    ui.global::<AppState>().on_category_toggle(|id| {
        state::with(|s| s.category_toggle(id as i64));
    });
    ui.global::<AppState>().on_category_add(|id| {
        state::with(|s| s.category_add(id as i64));
    });
    ui.global::<AppState>().on_create_category(|| {
        state::with(|s| s.create_category());
    });
    ui.global::<AppState>().on_open_guild_settings(|| {
        state::with(|s| s.open_guild_settings());
    });
    ui.global::<AppState>().on_gs_select_role(|id| {
        state::with(|s| s.gs_select_role(id as i64));
    });
    ui.global::<AppState>().on_gs_create_role(|| {
        state::with(|s| s.gs_create_role());
    });
    ui.global::<AppState>().on_gs_toggle_perm(|i| {
        state::with(|s| s.gs_toggle_perm(i));
    });
    ui.global::<AppState>().on_gs_save_role(|| {
        state::with(|s| s.gs_save_role());
    });
    ui.global::<AppState>().on_gs_delete_role(|| {
        state::with(|s| s.gs_delete_role());
    });
    ui.global::<AppState>().on_gs_move_role(|id, up| {
        state::with(|s| s.gs_move_role(id as i64, up));
    });
    ui.global::<AppState>().on_gs_tab_changed(|t| {
        state::with(|s| s.gs_tab_changed(t));
    });
    ui.global::<AppState>().on_gs_unban(|id| {
        state::with(|s| s.gs_unban(id as i64));
    });
    ui.global::<AppState>().on_ce_toggle_role(|id| {
        state::with(|s| s.ce_toggle_role(id as i64));
    });
    ui.global::<AppState>().on_ce_save(|| {
        state::with(|s| s.ce_save());
    });

    // ---- v0.7: mensajes ----
    ui.global::<AppState>().on_open_emoji_composer(|| {
        state::with(|s| s.open_emoji_composer());
    });
    ui.global::<AppState>().on_emoji_search(|q| {
        state::with(|s| s.emoji_search(&q));
    });
    ui.global::<AppState>().on_emoji_pick(|k| {
        state::with(|s| s.emoji_pick(&k));
    });
    ui.global::<AppState>().on_draft_changed(|t| {
        state::with(|s| s.draft_changed(&t));
    });
    ui.global::<AppState>().on_suggest_pick(|i| {
        state::with(|s| s.suggest_pick(i));
    });
    ui.global::<AppState>().on_thread_send(|t| {
        state::with(|s| s.thread_send(&t));
    });
    ui.global::<AppState>().on_open_inbox(|| {
        state::with(|s| s.open_inbox());
    });
    ui.global::<AppState>().on_fwd_search(|q| {
        state::with(|s| s.fwd_search(&q));
    });
    ui.global::<AppState>().on_fwd_pick(|i| {
        state::with(|s| s.fwd_pick(i));
    });
    ui.global::<AppState>().on_open_attachment_at(|m, i| {
        state::with(|s| s.open_attachment_at(m as i64, i.max(0) as usize));
    });
    ui.global::<AppState>().on_open_thread(|m| {
        state::with(|s| s.open_thread(m as i64));
    });
    ui.global::<AppState>().on_more_reactions(|m| {
        state::with(|s| s.more_reactions(m as i64));
    });
    ui.global::<AppState>().on_gs_emoji_upload(|| {
        state::with(|s| s.gs_emoji_upload());
    });
    ui.global::<AppState>().on_gs_emoji_delete(|id| {
        state::with(|s| s.gs_emoji_delete(id as i64));
    });

    // ---- v0.8: voz y grupos ----
    ui.global::<AppState>().on_watch_stream(|u, on| {
        state::with(|s| s.watch_stream(u as i64, on));
    });
    ui.global::<AppState>().on_set_ptt(|on| {
        state::with(|s| s.set_ptt(on));
    });
    ui.global::<AppState>().on_ptt_key(|t| {
        state::with(|s| s.ptt_key(&t));
    });
    ui.global::<AppState>().on_set_gate(|auto, db| {
        state::with(|s| s.set_gate(auto, db));
    });
    ui.global::<AppState>().on_play_sound(|id| {
        state::with(|s| s.play_sound(id as i64));
    });
    ui.global::<AppState>().on_gs_sound_upload(|| {
        state::with(|s| s.gs_sound_upload());
    });
    ui.global::<AppState>().on_gs_sound_delete(|id| {
        state::with(|s| s.gs_sound_delete(id as i64));
    });
    ui.global::<AppState>().on_set_share_activity(|on| {
        state::with(|s| s.set_share_activity(on));
    });
    ui.global::<AppState>().on_open_group_create(|| {
        state::with(|s| s.open_group_create());
    });
    ui.global::<AppState>().on_group_toggle(|id| {
        state::with(|s| s.group_toggle(id as i64));
    });
    ui.global::<AppState>().on_group_confirm(|| {
        state::with(|s| s.group_confirm());
    });
    ui.global::<AppState>().on_group_add_open(|| {
        state::with(|s| s.group_add_open());
    });
    ui.global::<AppState>().on_group_leave(|| {
        state::with(|s| s.group_leave());
    });
    ui.global::<AppState>().on_group_rename(|| {
        state::with(|s| s.group_rename());
    });

    // Arrastrar archivos a la ventana y Ctrl+V con archivos o imágenes.
    // Windows avisa de cada archivo por separado: se juntan y se suben de una vez.
    let dropped: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let mods = Cell::new(ModifiersState::empty());
    ui.window().on_winit_window_event(move |_, ev| match ev {
        WindowEvent::HoveredFile(_) => {
            state::with(|s| s.on_drop_hover(true));
            EventResult::Propagate
        }
        WindowEvent::HoveredFileCancelled => {
            state::with(|s| s.on_drop_hover(false));
            EventResult::Propagate
        }
        WindowEvent::DroppedFile(path) => {
            let first = dropped.borrow().is_empty();
            dropped.borrow_mut().push(path.clone());
            if first {
                let dropped = dropped.clone();
                slint::Timer::single_shot(Duration::from_millis(80), move || {
                    let paths = std::mem::take(&mut *dropped.borrow_mut());
                    state::with(|s| {
                        s.on_drop_hover(false);
                        let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                        if files.is_empty() {
                            s.toast("Solo se pueden enviar archivos (no carpetas)".into());
                        } else {
                            s.upload_paths(files);
                        }
                    });
                });
            }
            EventResult::Propagate
        }
        WindowEvent::ModifiersChanged(m) => {
            mods.set(m.state());
            EventResult::Propagate
        }
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed
                && !event.repeat
                && mods.get().control_key()
                && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v")) =>
        {
            if state::with(|s| s.paste()) == Some(true) { EventResult::PreventDefault } else { EventResult::Propagate }
        }
        // Ctrl+K: saltar rápido a un canal, servidor o chat
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed
                && !event.repeat
                && mods.get().control_key()
                && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("k")) =>
        {
            state::with(|s| s.toggle_quick());
            EventResult::PreventDefault
        }
        // Esc: cierra Ajustes (o cancela la tecla que se estaba grabando)
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed
                && !event.repeat
                && matches!(&event.logical_key, Key::Named(NamedKey::Escape)) =>
        {
            if state::with(|s| s.escape()) == Some(true) { EventResult::PreventDefault } else { EventResult::Propagate }
        }
        // Alt+↑/↓: canal o privado anterior/siguiente (con Shift, el siguiente sin leer; con Ctrl, servidor)
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed
                && mods.get().alt_key()
                && matches!(&event.logical_key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) =>
        {
            let dir = if matches!(&event.logical_key, Key::Named(NamedKey::ArrowUp)) { -1 } else { 1 };
            let (unread, guilds) = (mods.get().shift_key(), mods.get().control_key());
            state::with(|s| if guilds { s.step_guild(dir) } else { s.step_chat(dir, unread) });
            EventResult::PreventDefault
        }
        _ => EventResult::Propagate,
    });

    // v0.9.4: ajustes nuevos
    wire94::wire(&ui);
    wire95::wire(&ui);

    // v0.9: la app
    ui.global::<AppState>().on_set_theme(|m| {
        state::with(|s| s.set_theme(m));
    });
    ui.global::<AppState>().on_set_close_to_tray(|on| {
        state::with(|s| s.set_close_to_tray(on));
    });
    ui.global::<AppState>().on_set_autostart(|on| {
        state::with(|s| s.set_autostart(on));
    });
    ui.global::<AppState>().on_set_start_minimized(|on| {
        state::with(|s| s.set_start_minimized(on));
    });
    ui.global::<AppState>().on_totp_start(|| {
        state::with(|s| s.totp_start());
    });
    ui.global::<AppState>().on_totp_confirm(|| {
        state::with(|s| s.totp_confirm());
    });
    ui.global::<AppState>().on_totp_off(|| {
        state::with(|s| s.totp_off());
    });
    ui.global::<AppState>().on_change_username(|| {
        state::with(|s| s.change_username());
    });
    ui.global::<AppState>().on_change_password(|| {
        state::with(|s| s.change_password());
    });
    ui.global::<AppState>().on_logout_others(|| {
        state::with(|s| s.logout_others());
    });
    ui.global::<AppState>().on_unblock(|id| {
        state::with(|s| s.unblock(id as i64));
    });
    ui.global::<AppState>().on_do_update(|| {
        state::with(|s| s.do_update());
    });
    ui.global::<AppState>().on_qs_search(|q| {
        state::with(|s| s.qs_search(&q));
    });
    ui.global::<AppState>().on_qs_pick(|i| {
        state::with(|s| s.qs_pick(i));
    });

    // Ícono junto al reloj. Cerrar la ventana la esconde ahí (si está activado);
    // "Salir de Trokiu" en el menú del ícono la cierra de verdad.
    let tray = tray::create();
    let has_tray = tray.is_some();
    ui.window().on_close_requested(move || {
        if has_tray && state::with(|s| s.close_to_tray()).unwrap_or(false) {
            slint::CloseRequestResponse::HideWindow
        } else {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });
    let weak = ui.as_weak();
    let tray_timer = slint::Timer::default();
    if let Some(tray) = tray {
        tray_timer.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
            for ev in tray.poll() {
                match ev {
                    tray::TrayEv::Show => {
                        if let Some(ui) = weak.upgrade() {
                            let _ = ui.show();
                            ui.window().with_winit_window(|w| {
                                w.set_minimized(false);
                                w.focus_window();
                            });
                        }
                    }
                    tray::TrayEv::Quit => {
                        let _ = slint::quit_event_loop();
                    }
                }
            }
        });
    }

    // Al arrancar con Windows se abre escondido junto al reloj
    let minimized = has_tray && std::env::args().any(|a| a == "--minimized");
    if !minimized {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    let _ = ui.hide();
    Ok(())
}
