//! Cosas propias de Windows: notificaciones, número en la barra de tareas,
//! abrir enlaces/archivos. En otros sistemas son funciones vacías.

#[cfg_attr(not(windows), allow(dead_code))]
pub const APP_ID: &str = "Trokiu.Chat";

#[cfg(windows)]
mod imp {
    use std::{cell::RefCell, path::Path};

    use windows::{
        Win32::{
            Foundation::HWND,
            Graphics::Gdi::{CreateBitmap, DeleteObject, HGDIOBJ},
            System::{
                Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx},
                Registry::{HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW},
            },
            UI::{
                Shell::{ITaskbarList3, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW, TaskbarList},
                WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SW_SHOWNORMAL},
            },
        },
        core::{HSTRING, PCWSTR},
    };

    use super::APP_ID;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Registra la app para que sus notificaciones salgan como "Trokiu" con su ícono.
    pub fn init() {
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID));
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|p| std::path::PathBuf::from(p).join("Trokiu")) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let icon = dir.join("icono.png");
        let _ = std::fs::write(&icon, include_bytes!("../assets/icon-128.png"));
        let key_path = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
        unsafe {
            let mut key = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut key,
                None,
            )
            .is_ok()
            {
                for (name, value) in [("DisplayName", "Trokiu".to_string()), ("IconUri", icon.to_string_lossy().to_string())] {
                    let v = wide(&value);
                    let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                    let n = wide(name);
                    let _ = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes));
                }
                let _ = RegCloseKey(key);
            }
        }
    }

    /// Notificación de Windows. `on_click` se llama (en otro hilo) si la tocan.
    pub fn toast(title: &str, text: &str, on_click: impl Fn() + Send + 'static) {
        let icon = std::env::var_os("LOCALAPPDATA").map(|p| std::path::PathBuf::from(p).join("Trokiu").join("icono.png"));
        let mut t = tauri_winrt_notification::Toast::new(APP_ID).title(title).text1(text);
        if let Some(i) = icon.as_deref().filter(|p| p.exists()) {
            t = t.icon(i, tauri_winrt_notification::IconCrop::Circular, "Trokiu");
        }
        let _ = t
            .sound(None)
            .on_activated(move |_| {
                on_click();
                Ok(())
            })
            .show();
    }

    /// Abre un enlace o un archivo con el programa predeterminado.
    pub fn open(target: &str) {
        unsafe {
            ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }



    /// Abrir Trokiu al iniciar Windows (escondido junto al reloj).
    pub fn set_autostart(on: bool, minimized: bool) -> Result<(), String> {
        use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW};
        let run = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let name = wide("Trokiu");
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(run.as_ptr()), None, KEY_SET_VALUE, &mut key).is_err() {
                return Err("No se pudo cambiar el inicio de Windows".into());
            }
            let res = if on {
                let v = wide(&format!("\"{}\"{}", exe.display(), if minimized { " --minimized" } else { "" }));
                let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes))
            } else {
                RegDeleteValueW(key, PCWSTR(name.as_ptr()))
            };
            let _ = RegCloseKey(key);
            if on && res.is_err() {
                return Err("No se pudo activar el inicio con Windows".into());
            }
        }
        Ok(())
    }
    /// ¿Está apretada esa tecla (o botón del ratón) ahora mismo? Funciona aunque
    /// Trokiu no esté al frente (para pulsar para hablar dentro de un juego).
    pub fn key_down(vk: u32) -> bool {
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
    }

    /// Rutas de los programas abiertos (para saber a qué estás jugando).
    pub fn running_exes() -> Vec<String> {
        use windows::Win32::{
            Foundation::CloseHandle,
            System::{
                Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
                Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
            },
        };
        let mut out = Vec::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                        out.push(String::from_utf16_lossy(&buf[..len as usize]));
                    }
                    let _ = CloseHandle(h);
                }
                ok = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        out
    }
    pub fn show_in_folder(path: &Path) {
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    }

    thread_local! {
        static TASKBAR: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
        static LAST: RefCell<Option<HICON>> = const { RefCell::new(None) };
    }

    // Dígitos de 3×5 píxeles (para el número sobre el ícono)
    const DIGITS: [[u8; 5]; 11] = [
        [0b111, 0b101, 0b101, 0b101, 0b111],
        [0b010, 0b110, 0b010, 0b010, 0b111],
        [0b111, 0b001, 0b111, 0b100, 0b111],
        [0b111, 0b001, 0b111, 0b001, 0b111],
        [0b101, 0b101, 0b111, 0b001, 0b001],
        [0b111, 0b100, 0b111, 0b001, 0b111],
        [0b111, 0b100, 0b111, 0b101, 0b111],
        [0b111, 0b001, 0b010, 0b010, 0b010],
        [0b111, 0b101, 0b111, 0b101, 0b111],
        [0b111, 0b101, 0b111, 0b001, 0b111],
        [0b000, 0b010, 0b111, 0b010, 0b000], // "+"
    ];

    /// Ícono de 32×32: círculo rojo con el número en blanco (BGRA).
    fn badge_pixels(count: u32) -> Vec<u8> {
        const S: usize = 32;
        let mut px = vec![0u8; S * S * 4];
        let c = (S as f32 - 1.0) / 2.0;
        for y in 0..S {
            for x in 0..S {
                let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
                let a = (c + 0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    let i = (y * S + x) * 4;
                    px[i..i + 4].copy_from_slice(&[0x5b, 0x47, 0xf0, (a * 255.0) as u8]); // #f0475b
                }
            }
        }
        let glyphs: Vec<usize> = if count > 9 { vec![9, 10] } else { vec![count as usize] };
        let scale = if glyphs.len() == 1 { 4 } else { 3 };
        let gw = 3 * scale;
        let total = glyphs.len() * gw + (glyphs.len() - 1) * scale;
        let x0 = (S - total) / 2;
        let y0 = (S - 5 * scale) / 2;
        for (g, &d) in glyphs.iter().enumerate() {
            for (row, bits) in DIGITS[d].iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let x = x0 + g * (gw + scale) + col * scale + dx;
                                let y = y0 + row * scale + dy;
                                let i = (y * S + x) * 4;
                                px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                            }
                        }
                    }
                }
            }
        }
        px
    }

    /// Pone (o quita, con 0) el número rojo sobre el ícono de la barra de tareas.
    pub fn set_badge(hwnd: isize, count: u32) {
        let hwnd = HWND(hwnd as *mut _);
        TASKBAR.with_borrow_mut(|tb| unsafe {
            if tb.is_none() {
                if let Ok(t) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
                    if t.HrInit().is_ok() {
                        *tb = Some(t);
                    }
                }
            }
            let Some(t) = tb.as_ref() else { return };
            let icon = if count == 0 {
                None
            } else {
                let px = badge_pixels(count);
                let color = CreateBitmap(32, 32, 1, 32, Some(px.as_ptr() as *const _));
                let mask = CreateBitmap(32, 32, 1, 1, Some(vec![0u8; 32 * 32 / 8].as_ptr() as *const _));
                let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
                let icon = CreateIconIndirect(&info).ok();
                let _ = DeleteObject(HGDIOBJ(color.0));
                let _ = DeleteObject(HGDIOBJ(mask.0));
                icon
            };
            let desc = HSTRING::from(if count == 0 { String::new() } else { format!("{count} mensajes nuevos") });
            let _ = t.SetOverlayIcon(hwnd, icon.unwrap_or_default(), &desc);
            LAST.with_borrow_mut(|last| {
                if let Some(old) = last.take() {
                    let _ = DestroyIcon(old);
                }
                *last = icon;
            });
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub fn init() {}
    pub fn toast(_title: &str, _text: &str, _on_click: impl Fn() + Send + 'static) {}
    pub fn open(_target: &str) {}
    pub fn show_in_folder(_path: &Path) {}
    pub fn set_badge(_hwnd: isize, _count: u32) {}
    pub fn key_down(_vk: u32) -> bool {
        false
    }
    pub fn running_exes() -> Vec<String> {
        Vec::new()
    }
    pub fn set_autostart(_on: bool, _minimized: bool) -> Result<(), String> {
        Err("Solo en Windows".into())
    }
}

pub use imp::*;

/// Solo se abren enlaces web (nunca rutas ni otros protocolos que lleguen en un mensaje).
pub fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        open(url);
    }
}

/// ¿A qué está jugando? Juegos de Steam y Epic (por su carpeta) y algunos conocidos.
pub fn game_from_paths(paths: &[String]) -> Option<String> {
    const KNOWN: &[(&str, &str)] = &[
        ("fortniteclient-win64-shipping.exe", "Fortnite"),
        ("valorant-win64-shipping.exe", "VALORANT"),
        ("league of legends.exe", "League of Legends"),
        ("robloxplayerbeta.exe", "Roblox"),
        ("minecraft.windows.exe", "Minecraft"),
        ("gta5.exe", "Grand Theft Auto V"),
        ("gta5_enhanced.exe", "Grand Theft Auto V"),
        ("cs2.exe", "Counter-Strike 2"),
        ("r5apex.exe", "Apex Legends"),
        ("overwatch.exe", "Overwatch 2"),
        ("rocketleague.exe", "Rocket League"),
        ("dota2.exe", "Dota 2"),
        ("fc25.exe", "EA SPORTS FC 25"),
        ("fc26.exe", "EA SPORTS FC 26"),
        ("eldenring.exe", "ELDEN RING"),
        ("cod.exe", "Call of Duty"),
        ("re2.exe", "Resident Evil 2"),
        ("re4.exe", "Resident Evil 4"),
        ("re7.exe", "Resident Evil 7"),
    ];
    const SKIP: &[&str] = &["steamworks shared", "steamvr", "wallpaper_engine", "wallpaper engine", "steam controller configs", "launcher"];
    for p in paths {
        let lower = p.to_lowercase().replace('/', "\\");
        let exe = lower.rsplit('\\').next().unwrap_or("");
        if let Some((_, name)) = KNOWN.iter().find(|(e, _)| *e == exe) {
            return Some((*name).to_string());
        }
        // Minecraft de Java: javaw.exe desde la carpeta del juego
        if exe == "javaw.exe" && lower.contains("minecraft") {
            return Some("Minecraft".into());
        }
        for marker in ["\\steamapps\\common\\", "\\epic games\\"] {
            if let Some(i) = lower.find(marker) {
                let rest = &p[i + marker.len()..];
                let folder = rest.split(['\\', '/']).next().unwrap_or("");
                if !folder.is_empty() && !SKIP.contains(&folder.to_lowercase().as_str()) && !exe.contains("crash") {
                    return Some(folder.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn games() {
        let g = |p: &str| super::game_from_paths(&[p.to_string()]);
        assert_eq!(g(r"D:\SteamLibrary\steamapps\common\Hollow Knight\hollow_knight.exe").as_deref(), Some("Hollow Knight"));
        assert_eq!(g(r"C:\Program Files\Epic Games\Fortnite\FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe").as_deref(), Some("Fortnite"));
        assert_eq!(g(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\wallpaper32.exe"), None);
        assert_eq!(g(r"C:\Windows\explorer.exe"), None);
    }
}
