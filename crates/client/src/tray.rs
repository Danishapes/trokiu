//! Ícono junto al reloj de Windows: abrir Trokiu o salir del todo.

pub enum TrayEv {
    Show,
    Quit,
}

#[cfg(windows)]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
    open_id: tray_icon::menu::MenuId,
    quit_id: tray_icon::menu::MenuId,
}

#[cfg(windows)]
pub fn create() -> Option<Tray> {
    use tray_icon::{
        Icon, TrayIconBuilder,
        menu::{Menu, MenuItem, PredefinedMenuItem},
    };
    let img = image::load_from_memory(include_bytes!("../assets/icon-32.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
    let menu = Menu::new();
    let open = MenuItem::new("Abrir Trokiu", true, None);
    let quit = MenuItem::new("Salir de Trokiu", true, None);
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
    let icon = TrayIconBuilder::new()
        .with_tooltip("Trokiu")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    Some(Tray { _icon: icon, open_id: open.id().clone(), quit_id: quit.id().clone() })
}

#[cfg(windows)]
impl Tray {
    /// Lo que pasó desde la última vez (clic en el ícono o en el menú).
    pub fn poll(&self) -> Vec<TrayEv> {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent, menu::MenuEvent};
        let mut out = Vec::new();
        while let Ok(e) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                out.push(TrayEv::Show);
            }
        }
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if e.id == self.open_id {
                out.push(TrayEv::Show);
            } else if e.id == self.quit_id {
                out.push(TrayEv::Quit);
            }
        }
        out
    }
}

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
pub fn create() -> Option<Tray> {
    None
}

#[cfg(not(windows))]
impl Tray {
    pub fn poll(&self) -> Vec<TrayEv> {
        Vec::new()
    }
}
