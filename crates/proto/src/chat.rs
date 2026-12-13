//! Servidores, canales y mensajes.

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    #[default]
    Text,
    Voice,
    Dm,
    /// Hilo de un mensaje (no sale en la lista de canales).
    Thread,
    /// Grupo de mensajes privados.
    Group,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Text => "text",
            ChannelKind::Voice => "voice",
            ChannelKind::Dm => "dm",
            ChannelKind::Thread => "thread",
            ChannelKind::Group => "group",
        }
    }
    pub fn from_db(s: &str) -> Self {
        match s {
            "voice" => ChannelKind::Voice,
            "dm" => ChannelKind::Dm,
            "thread" => ChannelKind::Thread,
            "group" => ChannelKind::Group,
            _ => ChannelKind::Text,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Guild {
    pub id: Id,
    pub name: String,
    pub owner_id: Id,
    pub invite: String,
    pub channels: Vec<Channel>,
    /// Id del archivo del ícono del servidor (si tiene).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Imagen grande arriba de la lista de canales (v0.9.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// De qué trata el servidor (v0.9.14).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub roles: Vec<Role>,
    /// Permisos de @everyone.
    #[serde(default)]
    pub everyone_perms: u64,
    /// Tus permisos en el servidor.
    #[serde(default)]
    pub perms: u64,
    #[serde(default)]
    pub emojis: Vec<Emoji>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub id: Id,
    pub guild_id: Id,
    pub name: String,
    #[serde(default)]
    pub kind: ChannelKind,
    #[serde(default)]
    pub parent_id: Option<Id>,
    #[serde(default)]
    pub position: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topic: String,
    /// Máximo de personas en un canal de voz (0 = sin límite).
    #[serde(default)]
    pub user_limit: u32,
    /// Modo lento: segundos entre mensajes de una misma persona (0 = apagado).
    #[serde(default)]
    pub slowmode: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overwrites: Vec<Overwrite>,
    /// Tus permisos en este canal.
    #[serde(default)]
    pub perms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachKind {
    Image,
    #[default]
    File,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub kind: AttachKind,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Cuándo se borra del servidor (ms desde 1970; 0 = nunca).
    #[serde(default)]
    pub expires_at: i64,
    /// Ya se borró del servidor (quien lo bajó antes lo tiene en su PC).
    #[serde(default)]
    pub expired: bool,
}

/// Vista previa de un enlace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Embed {
    pub url: String,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Imagen guardada en el servidor (id de archivo).
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub image_w: u32,
    #[serde(default)]
    pub image_h: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyRef {
    pub id: Id,
    pub author: String,
    /// Primeras palabras del mensaje original.
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub users: Vec<Id>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: Id,
    pub channel_id: Id,
    pub author: User,
    pub content: String,
    /// Milisegundos desde 1970 (UTC).
    pub created_at: i64,
    #[serde(default)]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ReplyRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed: Option<Embed>,
    #[serde(default)]
    pub pinned: bool,
    /// Todos los archivos (el primero también va en `attachment` para apps viejas).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<ForwardRef>,
    /// Mencionó a  o  (con permiso).
    #[serde(default)]
    pub mention_all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mention_roles: Vec<Id>,
    /// Aviso de llamada en un privado o grupo (no es texto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<CallInfo>,
}

/// Llamada en un privado o grupo: quién la empezó, quién entró y cuándo terminó.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CallInfo {
    pub started_by: Id,
    #[serde(default)]
    pub joined: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

impl CallInfo {
    /// Terminó sin que nadie más entrara.
    pub fn missed(&self) -> bool {
        self.ended_at.is_some() && self.joined.len() <= 1
    }
}

/// Mensajes sin leer de un canal o privado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct UnreadInfo {
    pub channel_id: Id,
    pub count: u32,
    pub mentions: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadInfo {
    pub id: Id,
    pub name: String,
    pub count: u32,
    pub last_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForwardRef {
    pub author: String,
    /// Dónde estaba ("#general", "un privado").
    pub place: String,
    pub at: i64,
}

/// Emoji propio de un servidor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Emoji {
    pub id: Id,
    pub name: String,
    pub file: String,
}
