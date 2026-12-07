//! Permisos por rol. Se guardan como bits.

pub const VIEW: u64 = 1 << 0;
pub const SEND: u64 = 1 << 1;
pub const ATTACH: u64 = 1 << 2;
pub const REACT: u64 = 1 << 3;
pub const MENTION_EVERYONE: u64 = 1 << 4;
pub const MANAGE_MESSAGES: u64 = 1 << 5;
pub const CONNECT: u64 = 1 << 6;
pub const SPEAK: u64 = 1 << 7;
pub const STREAM: u64 = 1 << 8;
pub const MUTE_MEMBERS: u64 = 1 << 9;
pub const DEAFEN_MEMBERS: u64 = 1 << 10;
pub const MOVE_MEMBERS: u64 = 1 << 11;
pub const CREATE_INVITE: u64 = 1 << 12;
pub const CHANGE_NICK: u64 = 1 << 13;
pub const MANAGE_NICKS: u64 = 1 << 14;
pub const KICK: u64 = 1 << 15;
pub const BAN: u64 = 1 << 16;
pub const TIMEOUT: u64 = 1 << 17;
pub const MANAGE_CHANNELS: u64 = 1 << 18;
pub const MANAGE_ROLES: u64 = 1 << 19;
pub const MANAGE_GUILD: u64 = 1 << 20;
pub const ADMIN: u64 = 1 << 21;
pub const MANAGE_EMOJIS: u64 = 1 << 22;
pub const ALL: u64 = (1 << 23) - 1;

/// Lo que puede hacer todo el mundo en un servidor nuevo.
pub const DEFAULT: u64 = VIEW | SEND | ATTACH | REACT | CONNECT | SPEAK | STREAM | CREATE_INVITE | CHANGE_NICK;
/// Lo que se puede cambiar canal por canal.
pub const CHANNEL: u64 =
    VIEW | SEND | ATTACH | REACT | MENTION_EVERYONE | MANAGE_MESSAGES | CONNECT | SPEAK | STREAM | MUTE_MEMBERS | DEAFEN_MEMBERS | MOVE_MEMBERS;
/// Lo que se pierde mientras estás aislado.
pub const TIMEOUT_DENY: u64 = SEND | ATTACH | REACT | CONNECT | SPEAK | STREAM | CHANGE_NICK | CREATE_INVITE;

/// Para la interfaz: (bit, nombre, explicación).
pub const LIST: &[(u64, &str, &str)] = &[
    (ADMIN, "Administrador", "Puede hacer todo. Dalo con cuidado"),
    (MANAGE_GUILD, "Gestionar servidor", "Cambiar nombre, ícono e invitación"),
    (MANAGE_ROLES, "Gestionar roles", "Crear y editar roles más bajos que el suyo"),
    (MANAGE_CHANNELS, "Gestionar canales", "Crear, editar, ordenar y borrar canales"),
    (MANAGE_EMOJIS, "Gestionar emojis y sonidos", "Subir y borrar emojis y sonidos de la mesa de sonidos"),
    (KICK, "Expulsar miembros", "Sacar a alguien del servidor"),
    (BAN, "Banear miembros", "Sacar a alguien y que no pueda volver"),
    (TIMEOUT, "Aislar miembros", "Que alguien no pueda escribir ni hablar por un rato"),
    (MANAGE_NICKS, "Gestionar apodos", "Cambiar el apodo de los demás"),
    (CHANGE_NICK, "Cambiar apodo", "Ponerse un apodo propio"),
    (CREATE_INVITE, "Crear invitación", "Ver y compartir el código de invitación"),
    (VIEW, "Ver canales", "Ver los canales y leer los mensajes"),
    (SEND, "Enviar mensajes", "Escribir en los canales de texto"),
    (ATTACH, "Adjuntar archivos", "Mandar fotos y archivos"),
    (REACT, "Reaccionar", "Poner reacciones a los mensajes"),
    (MENTION_EVERYONE, "Mencionar @everyone", "Avisar a todos con @everyone o @here"),
    (MANAGE_MESSAGES, "Gestionar mensajes", "Borrar y fijar mensajes de otros"),
    (CONNECT, "Conectarse", "Entrar a los canales de voz"),
    (SPEAK, "Hablar", "Hablar en los canales de voz"),
    (STREAM, "Video y pantalla", "Prender la cámara y compartir pantalla"),
    (MUTE_MEMBERS, "Silenciar miembros", "Silenciar a otros en la voz"),
    (DEAFEN_MEMBERS, "Ensordecer miembros", "Ensordecer a otros en la voz"),
    (MOVE_MEMBERS, "Mover miembros", "Mover o desconectar a otros de la voz"),
];

/// Permisos de alguien en el servidor (`channel` = permisos de ese canal).
/// `roles`: (id, permisos) de los roles que tiene.
pub fn compute(
    owner: bool,
    everyone: u64,
    roles: &[(super::Id, u64)],
    channel: Option<&[super::Overwrite]>,
    timed_out: bool,
) -> u64 {
    if owner {
        return ALL;
    }
    let mut p = roles.iter().fold(everyone, |acc, r| acc | r.1);
    if p & ADMIN != 0 {
        return ALL;
    }
    if let Some(ows) = channel {
        if let Some(o) = ows.iter().find(|o| o.role_id == 0) {
            p = (p & !o.deny) | o.allow;
        }
        let (mut allow, mut deny) = (0, 0);
        for o in ows.iter().filter(|o| o.role_id != 0 && roles.iter().any(|r| r.0 == o.role_id)) {
            allow |= o.allow;
            deny |= o.deny;
        }
        p = (p & !deny) | allow;
        if p & VIEW == 0 {
            return 0;
        }
    }
    if timed_out {
        p &= !TIMEOUT_DENY;
    }
    p
}
