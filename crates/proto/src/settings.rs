//! Ajustes de la cuenta que viven en el servidor (v0.9.4): privacidad, perfil
//! completo (banner, color, "sobre mí") y dispositivos con sesión abierta.

use serde::{Deserialize, Serialize};

use crate::*;

/// "Sobre mí": hasta 190 caracteres.
pub const MAX_BIO_CHARS: usize = 190;
pub const MAX_PRONOUNS_CHARS: usize = 40;

/// Quién puede escribirte y mandarte solicitudes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Privacy {
    /// Mensajes privados de gente de tus servidores que no es tu amiga.
    pub dm_from_servers: bool,
    /// Solicitudes de amistad: 0 cualquiera · 1 solo gente de tus servidores · 2 nadie.
    pub friend_requests: u8,
}

impl Default for Privacy {
    fn default() -> Self {
        Self { dm_from_servers: true, friend_requests: 0 }
    }
}

/// Lo que se ve al abrir el perfil de alguien (además de su foto y estado).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileExtra {
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub pronouns: String,
    /// Imagen de fondo del perfil (id del archivo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Color del perfil (0xRRGGBB) cuando no hay banner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
}

/// Un dispositivo con la sesión abierta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Identificador para cerrarla (no es la clave de la sesión).
    pub id: String,
    /// "Windows · NOMBRE-PC"
    pub device: String,
    pub created_at: i64,
    /// Última vez que se conectó (ms).
    pub last_seen: i64,
    /// Es este dispositivo.
    pub current: bool,
}

/// Reacción "súper" (con brillo y animación): su clave lleva "!" delante.
pub fn super_key(key: &str) -> String {
    format!("!{key}")
}

/// Quita el "!" de una súper reacción: (clave normal, ¿es súper?).
pub fn split_super(key: &str) -> (&str, bool) {
    match key.strip_prefix('!') {
        Some(k) => (k, true),
        None => (key, false),
    }
}

/// Emoji de servidor escrito en un mensaje: `<:nombre:id>` (sirve en cualquier chat).
pub fn emoji_tag(name: &str, id: Id) -> String {
    format!("<:{name}:{id}>")
}

/// Lee `<:nombre:id>` al principio del texto: (nombre, id, bytes que ocupa).
pub fn parse_emoji_tag(s: &str) -> Option<(&str, Id, usize)> {
    let rest = s.strip_prefix("<:")?;
    let end = rest.find('>')?;
    let (name, id) = rest[..end].rsplit_once(':')?;
    if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some((name, id.parse().ok()?, end + 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_tags() {
        assert_eq!(emoji_tag("pana", 7), "<:pana:7>");
        assert_eq!(parse_emoji_tag("<:pana:7> hola"), Some(("pana", 7, 9)));
        assert_eq!(parse_emoji_tag("<:pa na:7>"), None);
        assert_eq!(parse_emoji_tag("<:pana:x>"), None);
        assert_eq!(parse_emoji_tag("<pana:7>"), None);
    }

    #[test]
    fn super_keys() {
        assert_eq!(split_super(&super_key("fire")), ("fire", true));
        assert_eq!(split_super("c:3"), ("c:3", false));
    }

    #[test]
    fn privacy_defaults() {
        let p: Privacy = serde_json::from_str(r#"{"dm_from_servers":true,"friend_requests":0}"#).unwrap();
        assert_eq!(p, Privacy::default());
    }
}
