//! Revisar y limpiar textos: nombres, mensajes, enlaces y menciones.

use crate::*;

/// Primer enlace http(s) de un texto.
pub fn first_url(text: &str) -> Option<&str> {
    text.split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| w.trim_end_matches(|c: char| matches!(c, ')' | ']' | '>' | ',' | '.' | '!' | '?' | '"' | '\'')))
        .filter(|w| w.len() > 10 && w.len() <= 2000)
}

/// Usuario: 3 a 32 caracteres, letras, números, `_` y `.`.
pub fn clean_username(s: &str) -> Result<String, &'static str> {
    let s = s.trim();
    let n = s.chars().count();
    if !(3..=32).contains(&n) {
        return Err("El usuario debe tener entre 3 y 32 caracteres");
    }
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
        return Err("El usuario solo puede tener letras, números, _ y .");
    }
    Ok(s.to_owned())
}

pub fn check_password(s: &str) -> Result<(), &'static str> {
    match s.chars().count() {
        0..=7 => Err("La contraseña debe tener al menos 8 caracteres"),
        8..=128 => Ok(()),
        _ => Err("La contraseña es demasiado larga"),
    }
}

/// Nombre de servidor: 1 a 50 caracteres visibles.
pub fn clean_guild_name(s: &str) -> Result<String, &'static str> {
    let s: String = s.trim().chars().filter(|c| !c.is_control()).collect();
    match s.chars().count() {
        0 => Err("Ponle un nombre al servidor"),
        1..=50 => Ok(s),
        _ => Err("El nombre del servidor es muy largo (máx. 50)"),
    }
}

/// Canal: minúsculas, espacios -> guiones, 1 a 32 caracteres.
pub fn clean_channel_name(s: &str) -> Result<String, &'static str> {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_whitespace() || c == '-' {
            if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        } else if c.is_alphanumeric() || c == '_' {
            out.extend(c.to_lowercase());
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    match out.chars().count() {
        0 => Err("Ponle un nombre al canal"),
        1..=32 => Ok(out),
        _ => Err("El nombre del canal es muy largo (máx. 32)"),
    }
}

/// Canal de voz: se permite texto normal (con mayúsculas y espacios), 1 a 32 caracteres.
pub fn clean_voice_name(s: &str) -> Result<String, &'static str> {
    let s: String = s.trim().chars().filter(|c| !c.is_control()).collect();
    match s.chars().count() {
        0 => Err("Ponle un nombre al canal"),
        1..=32 => Ok(s),
        _ => Err("El nombre del canal es muy largo (máx. 32)"),
    }
}

pub fn clean_message(s: &str) -> Result<String, &'static str> {
    let s = s.trim();
    match s.chars().count() {
        0 => Err("El mensaje está vacío"),
        n if n > MAX_MESSAGE_CHARS => Err("El mensaje es muy largo (máx. 4000 caracteres)"),
        _ => Ok(s.to_owned()),
    }
}

pub fn clean_status_text(s: &str) -> Result<String, &'static str> {
    let s: String = s.trim().chars().filter(|c| !c.is_control()).collect();
    if s.chars().count() > MAX_STATUS_CHARS {
        return Err("El estado es muy largo (máx. 60)");
    }
    Ok(s)
}


/// Texto corto de una línea (apodos, roles, categorías): sin controles, 1..=max.
pub fn clean_label(s: &str, max: usize, what: &'static str) -> Result<String, String> {
    let s: String = s.trim().chars().filter(|c| !c.is_control()).collect();
    match s.chars().count() {
        0 => Err(format!("Ponle un nombre al {what}")),
        n if n > max => Err(format!("El {what} es muy largo (máx. {max})")),
        _ => Ok(s),
    }
}

/// Tema de un canal: hasta 300 caracteres (se permite vacío).
pub fn clean_topic(s: &str) -> Result<String, &'static str> {
    let s: String = s.trim().chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    if s.chars().count() > 300 {
        return Err("El tema es muy largo (máx. 300)");
    }
    Ok(s)
}
/// Tapa los spoilers (`||texto||`) para mostrarlos donde no se pueden destapar:
/// notificaciones y citas. Un `||` sin pareja (cita recortada) tapa hasta el final.
pub fn hide_spoilers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, part) in s.split("||").enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
        } else if !part.is_empty() {
            out.push_str("▒▒▒▒");
        } else {
            out.push_str("||||");
        }
    }
    out
}

/// ¿El mensaje menciona a este usuario? (@nombre, sin distinguir mayúsculas)
pub fn mentions(content: &str, username: &str) -> bool {
    let needle = format!("@{}", username.to_lowercase());
    let hay = content.to_lowercase();
    hay.match_indices(&needle).any(|(i, _)| {
        let after = hay[i + needle.len()..].chars().next();
        !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoilers_are_hidden() {
        assert_eq!(hide_spoilers("el final: ||muere|| jaja"), "el final: ▒▒▒▒ jaja");
        assert_eq!(hide_spoilers("recortado ||secre"), "recortado ▒▒▒▒");
        assert_eq!(hide_spoilers("sin nada"), "sin nada");
    }

    #[test]
    fn channel_names() {
        assert_eq!(clean_channel_name("  Hola Mundo ").unwrap(), "hola-mundo");
        assert_eq!(clean_channel_name("memes!!  2026").unwrap(), "memes-2026");
        assert!(clean_channel_name("   ").is_err());
    }

    #[test]
    fn usernames() {
        assert!(clean_username("nico_7").is_ok());
        assert!(clean_username("ab").is_err());
        assert!(clean_username("con espacio").is_err());
    }

    #[test]
    fn roundtrip_and_old_clients() {
        // Una app vieja (sin reply/attachment) sigue siendo entendida
        let old = r#"{"t":"Send","d":{"channel_id":3,"content":"hola"}}"#;
        let m: ClientMsg = serde_json::from_str(old).unwrap();
        assert!(matches!(m, ClientMsg::Send { reply_to: None, attachment: None, .. }));
        // Y un usuario sin foto se manda compacto
        let u = serde_json::to_string(&User::new(1, "ana")).unwrap();
        assert_eq!(u, r#"{"id":1,"username":"ana"}"#);
    }

    #[test]
    fn urls_in_text() {
        assert_eq!(first_url("mira esto: https://github.com/x/y."), Some("https://github.com/x/y"));
        assert_eq!(first_url("(https://ejemplo.com/a)"), None); // empieza con paréntesis
        assert_eq!(first_url("sin enlaces"), None);
    }

    #[test]
    fn permissions() {
        use perm::*;
        let ev = DEFAULT;
        // el dueño todo; admin todo
        assert_eq!(compute(true, 0, &[], None, false), ALL);
        assert_eq!(compute(false, ev, &[(5, ADMIN)], None, false), ALL);
        // canal privado:  sin ver, el rol 7 sí
        let ows = [Overwrite { role_id: 0, allow: 0, deny: VIEW }, Overwrite { role_id: 7, allow: VIEW, deny: 0 }];
        assert_eq!(compute(false, ev, &[], Some(&ows), false), 0);
        assert!(compute(false, ev, &[(7, 0)], Some(&ows), false) & VIEW != 0);
        // aislado: ve pero no escribe
        let p = compute(false, ev, &[], None, true);
        assert!(p & VIEW != 0 && p & SEND == 0 && p & CONNECT == 0);
        // un mensaje viejo sin campos nuevos se sigue entendiendo
        let g: Guild = serde_json::from_str(r#"{"id":1,"name":"a","owner_id":1,"invite":"x","channels":[{"id":2,"guild_id":1,"name":"g"}]}"#).unwrap();
        assert!(g.roles.is_empty() && g.channels[0].parent_id.is_none());
    }

    #[test]
    fn mention_detection() {
        assert!(mentions("hola @Nico, ven", "nico"));
        assert!(mentions("@nico", "Nico"));
        assert!(!mentions("@nicolasito", "nico"));
        assert!(!mentions("nico sin arroba", "nico"));
    }
}
