//! Personas: usuarios, estados, miembros, roles, amigos y grupos.

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Online,
    Idle,
    Dnd,
    Invisible,
    Offline,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Online => "online",
            Status::Idle => "idle",
            Status::Dnd => "dnd",
            Status::Invisible => "invisible",
            Status::Offline => "offline",
        }
    }
    pub fn from_db(s: &str) -> Self {
        match s {
            "idle" => Status::Idle,
            "dnd" => Status::Dnd,
            "invisible" => Status::Invisible,
            _ => Status::Online,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub user: User,
    pub online: bool,
    #[serde(default)]
    pub status: Status,
    /// Roles que tiene en el servidor.
    #[serde(default)]
    pub roles: Vec<Id>,
    /// Apodo en el servidor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nick: Option<String>,
    /// Aislado hasta (ms desde 1970; 0 = no).
    #[serde(default)]
    pub timeout_until: i64,
    /// Silenciado / ensordecido por un moderador.
    #[serde(default)]
    pub server_mute: bool,
    #[serde(default)]
    pub server_deaf: bool,
    /// "Jugando a …"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// Foto propia en este servidor (si puso una).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceMember {
    pub user: User,
    pub muted: bool,
    pub deafened: bool,
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub screen: bool,
    #[serde(default)]
    pub server_mute: bool,
    #[serde(default)]
    pub server_deaf: bool,
    /// Desde cuándo está en la sala (ms desde 1970).
    #[serde(default)]
    pub since: i64,
}

/// Un rol del servidor. Mayor `position` = más arriba en la jerarquía.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub id: Id,
    pub name: String,
    /// 0xRRGGBB (0 = sin color).
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub perms: u64,
    #[serde(default)]
    pub position: i32,
    /// Se muestra aparte en la lista de miembros.
    #[serde(default)]
    pub hoist: bool,
}

/// Permisos de un canal para un rol (`role_id` 0 = @everyone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overwrite {
    pub role_id: Id,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub position: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BanEntry {
    pub user: User,
    pub reason: String,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FriendState {
    /// Son amigos.
    Friend,
    /// Te mandó solicitud.
    Incoming,
    /// Le mandaste solicitud.
    Outgoing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Friend {
    pub user: User,
    pub state: FriendState,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
}

/// Conversación privada con otra persona.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dm {
    pub channel_id: Id,
    pub user: User,
    /// Id del último mensaje (para ordenar la lista).
    pub last_message: Id,
    /// Si es un grupo: nombre y miembros (`user` es uno de ellos, para apps viejas).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<GroupInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupInfo {
    pub name: String,
    pub owner: Id,
    pub members: Vec<User>,
    /// Foto del grupo (v0.9.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Sonido de la mesa de sonidos de un servidor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: Id,
    pub name: String,
    pub file: String,
}

/// Máximo de personas en un grupo (contándote).
pub const MAX_GROUP: usize = 10;
/// Tamaño máximo de un sonido de la mesa de sonidos.
pub const MAX_SOUND_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: Id,
    pub username: String,
    /// Id del archivo de su foto (si tiene).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status_text: String,
}

impl User {
    pub fn new(id: Id, username: impl Into<String>) -> Self {
        Self { id, username: username.into(), ..Default::default() }
    }
}
