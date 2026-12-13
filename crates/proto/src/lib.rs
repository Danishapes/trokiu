//! Protocolo de Trokiu: mensajes JSON que viajan por el WebSocket.
//! Lo comparten el servidor y la app, así nunca se desincronizan.
//! Los campos nuevos llevan `#[serde(default)]` para que apps viejas sigan funcionando.

use serde::{Deserialize, Serialize};

pub mod voice;

pub type Id = i64;

/// Largo máximo de un mensaje.
pub const MAX_MESSAGE_CHARS: usize = 4000;
pub const HISTORY_PAGE: u32 = 50;
/// Resultados por página del buscador.
pub const SEARCH_PAGE: u32 = 25;
/// Tamaño máximo de un archivo adjunto (4 GB).
pub const MAX_UPLOAD: u64 = 4 * 1024 * 1024 * 1024;
/// Hasta este tamaño un archivo es "normal": dura 30 días en el servidor.
pub const SMALL_FILE: u64 = 25 * 1024 * 1024;
/// Días que duran en el servidor los archivos normales y los grandes.
pub const SMALL_FILE_DAYS: i64 = 30;
pub const BIG_FILE_DAYS: i64 = 3;
/// Espacio máximo para archivos grandes en el servidor (15 GB).
pub const BIG_FILES_QUOTA: u64 = 15 * 1024 * 1024 * 1024;
pub const MAX_STATUS_CHARS: usize = 60;

/// Las 8 reacciones rápidas (las primeras de EMOJIS).
pub const REACTIONS: [&str; 8] = ["like", "love", "laugh", "wow", "sad", "fire", "party", "eyes"];

/// Emojis incluidos: (nombre, código Twemoji). En el texto se escriben `:nombre:`.
/// Los emojis propios de un servidor van como `c:<id>` en las reacciones.
pub const EMOJIS: &[(&str, &str)] = &[
    ("like", "1f44d"), ("love", "2764"), ("laugh", "1f602"), ("wow", "1f62e"), ("sad", "1f622"), ("fire", "1f525"),
    ("party", "1f389"), ("eyes", "1f440"), ("smile", "1f604"), ("grin", "1f601"), ("rofl", "1f923"), ("wink", "1f609"),
    ("blush", "1f60a"), ("heart_eyes", "1f60d"), ("kiss", "1f618"), ("yum", "1f60b"), ("cool", "1f60e"),
    ("thinking", "1f914"), ("neutral", "1f610"), ("roll_eyes", "1f644"), ("smirk", "1f60f"), ("sleepy", "1f634"),
    ("sob", "1f62d"), ("angry", "1f620"), ("rage", "1f621"), ("skull", "1f480"), ("clown", "1f921"), ("ghost", "1f47b"),
    ("poop", "1f4a9"), ("alien", "1f47d"), ("robot", "1f916"), ("monkey", "1f648"), ("clap", "1f44f"), ("pray", "1f64f"),
    ("muscle", "1f4aa"), ("wave", "1f44b"), ("ok", "1f44c"), ("dislike", "1f44e"), ("victory", "270c"),
    ("point_up", "261d"), ("hundred", "1f4af"), ("star", "2b50"), ("sparkles", "2728"), ("check", "2705"),
    ("cross", "274c"), ("question", "2753"), ("warning", "26a0"), ("zap", "26a1"), ("broken_heart", "1f494"),
    ("purple_heart", "1f49c"), ("gift", "1f381"), ("cake", "1f382"), ("beer", "1f37a"), ("pizza", "1f355"),
    ("taco", "1f32e"), ("coffee", "2615"), ("soccer", "26bd"), ("game", "1f3ae"), ("music", "1f3b5"), ("rocket", "1f680"),
    ("money", "1f4b0"), ("crown", "1f451"), ("trophy", "1f3c6"), ("venezuela", "1f1fb-1f1ea"),
];

/// Posición de un emoji incluido (para ordenar reacciones).
pub fn emoji_index(name: &str) -> Option<usize> {
    EMOJIS.iter().position(|e| e.0 == name)
}

/// El emoji como texto Unicode (para mostrarlo dentro de una frase).
pub fn emoji_char(name: &str) -> Option<String> {
    let code = EMOJIS.iter().find(|e| e.0 == name)?.1;
    code.split('-').map(|h| u32::from_str_radix(h, 16).ok().and_then(char::from_u32)).collect()
}

/// Máximo de archivos en un mensaje.
pub const MAX_ATTACHMENTS: usize = 10;
/// Un archivo cuyo nombre empieza así se ve tapado (spoiler) hasta que le den clic.
pub const SPOILER_PREFIX: &str = "SPOILER_";
/// Opciones del modo lento (segundos).
pub const SLOWMODE_STEPS: &[u32] = &[0, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", content = "d")]
pub enum ClientMsg {
    Register {
        username: String,
        password: String,
        /// "Windows · NOMBRE-PC" (para la lista de dispositivos).
        #[serde(default)]
        device: String,
    },
    Login {
        username: String,
        password: String,
        /// Código de la app de verificación (si la cuenta tiene verificación en 2 pasos).
        #[serde(default)]
        totp: Option<String>,
        #[serde(default)]
        device: String,
    },
    Resume {
        token: String,
        #[serde(default)]
        device: String,
    },
    CreateGuild {
        name: String,
        /// Plantilla (v0.9.5): ver [`TEMPLATES`]. Vacía = un canal de texto y uno de voz.
        #[serde(default)]
        template: String,
    },
    JoinGuild { invite: String },
    CreateChannel {
        guild_id: Id,
        name: String,
        #[serde(default)]
        kind: ChannelKind,
        /// Categoría donde va (v0.6).
        #[serde(default)]
        parent_id: Option<Id>,
    },
    History { channel_id: Id, before: Option<Id> },
    Send {
        channel_id: Id,
        content: String,
        #[serde(default)]
        reply_to: Option<Id>,
        /// Id de un archivo ya subido con POST /api/upload.
        #[serde(default)]
        attachment: Option<String>,
        /// Varios archivos (v0.7). Si viene, manda sobre `attachment`.
        #[serde(default)]
        attachments: Vec<String>,
    },
    EditMessage { message_id: Id, content: String },
    DeleteMessage { message_id: Id },
    React { message_id: Id, emoji: String, on: bool },
    /// "Estoy escribiendo" (la app lo manda como mucho cada 3 s).
    Typing { channel_id: Id },
    Members { guild_id: Id },
    // Amigos y mensajes directos
    FriendRequest { username: String },
    FriendAccept { user_id: Id },
    /// Rechaza, cancela o elimina (según el caso).
    FriendRemove { user_id: Id },
    OpenDm { user_id: Id },
    // Perfil
    SetProfile { status_text: String, avatar: Option<String> },
    SetPresence { status: Status },
    // Administración del servidor
    GuildRename { guild_id: Id, name: String },
    NewInvite { guild_id: Id },
    ChannelDelete { channel_id: Id },
    Kick { guild_id: Id, user_id: Id },
    LeaveGuild { guild_id: Id },
    GuildDelete { guild_id: Id },
    // Voz
    VoiceJoin { channel_id: Id },
    VoiceLeave,
    VoiceSet { muted: bool, deafened: bool },
    /// La app avisa si le llega el UDP; si no, el servidor le manda el audio por el WebSocket.
    VoiceTransport { udp: bool },
    /// No contestar una llamada de un mensaje directo.
    CallDecline { channel_id: Id },
    /// Empieza/termina de enviar cámara o pantalla en la sala de voz.
    VideoSet { camera: bool, screen: bool },
    /// Pide a quien transmite una imagen completa (se perdió algo).
    VideoKeyframe { user_id: Id },
    // Más cosas de mensajes y servidores
    Pin { message_id: Id, on: bool },
    Pins { channel_id: Id },
    /// Busca en un servidor (todos sus canales de texto y sus hilos) o en un privado.
    /// `query` admite filtros (ver `search::parse`); `order`: 0 recientes · 1 antiguos · 2 relevancia.
    /// `tz`: minutos que la hora local va por delante de UTC (para antes:/después:/durante:).
    Search {
        guild_id: Option<Id>,
        channel_id: Option<Id>,
        query: String,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        order: u8,
        #[serde(default)]
        tz: i32,
    },
    GuildIcon { guild_id: Id, icon: Option<String> },
    ChannelRename { channel_id: Id, name: String },
    Profile { user_id: Id },
    // ----- v0.6: roles, permisos y moderación -----
    RoleCreate { guild_id: Id, name: String },
    /// Cambia nombre, color, permisos y "mostrar aparte" de un rol.
    RoleUpdate { guild_id: Id, role: Role },
    RoleDelete { guild_id: Id, role_id: Id },
    /// Sube o baja un rol en la jerarquía.
    RoleMove { guild_id: Id, role_id: Id, up: bool },
    /// Permisos de @everyone (todos los miembros).
    EveryonePerms { guild_id: Id, perms: u64 },
    MemberRole { guild_id: Id, user_id: Id, role_id: Id, on: bool },
    /// Apodo en el servidor (vacío = quitarlo).
    SetNick { guild_id: Id, user_id: Id, nick: String },
    Ban { guild_id: Id, user_id: Id, reason: String },
    Unban { guild_id: Id, user_id: Id },
    Bans { guild_id: Id },
    /// Aislar: sin escribir ni hablar por unos minutos (0 = quitar el aislamiento).
    Timeout { guild_id: Id, user_id: Id, minutes: u32 },
    ServerMute { guild_id: Id, user_id: Id, on: bool },
    ServerDeafen { guild_id: Id, user_id: Id, on: bool },
    /// Mueve a alguien a otro canal de voz del mismo servidor.
    VoiceMove { user_id: Id, channel_id: Id },
    /// Saca a alguien de la voz.
    VoiceKick { user_id: Id },
    CategoryCreate { guild_id: Id, name: String },
    CategoryRename { category_id: Id, name: String },
    CategoryDelete { category_id: Id },
    CategoryMove { category_id: Id, up: bool },
    /// Edita un canal: nombre, tema, límite de voz, categoría y permisos por rol.
    ChannelEdit {
        channel_id: Id,
        name: String,
        topic: String,
        user_limit: u32,
        parent_id: Option<Id>,
        overwrites: Vec<Overwrite>,
        /// Modo lento en segundos (0 = apagado).
        #[serde(default)]
        slowmode: u32,
    },
    ChannelMove { channel_id: Id, up: bool },
    // ----- v0.7: mensajes -----
    EmojiCreate { guild_id: Id, name: String, file: String },
    EmojiDelete { emoji_id: Id },
    /// Abre un hilo a partir de un mensaje.
    ThreadCreate { message_id: Id, name: String },
    /// Reenvía un mensaje a otro canal o privado.
    Forward { message_id: Id, channel_id: Id },
    /// Últimas veces que te mencionaron.
    Inbox,
    // ----- v0.8: voz -----
    /// Ver (o dejar de ver) la pantalla que comparte alguien. Al primer uso, la app
    /// pasa a "solo lo que elijo ver" (las apps viejas reciben todo).
    VideoWatch { user_id: Id, on: bool },
    SoundCreate { guild_id: Id, name: String, file: String },
    SoundDelete { sound_id: Id },
    /// Toca un sonido de la mesa de sonidos en tu sala de voz.
    SoundPlay { sound_id: Id },
    /// "Jugando a …" (None = nada).
    SetActivity { text: Option<String> },
    // Grupos de mensajes privados
    GroupCreate { user_ids: Vec<Id>, name: String },
    GroupAdd { channel_id: Id, user_id: Id },
    GroupLeave { channel_id: Id },
    GroupRename { channel_id: Id, name: String },
    // ----- v0.9: cuenta y seguridad -----
    ChangePassword { old: String, new: String },
    ChangeUsername { username: String, password: String },
    /// Cierra la sesión en todos los demás dispositivos.
    LogoutOthers,
    /// Prepara la verificación en 2 pasos (devuelve el secreto para la app).
    TotpSetup,
    TotpEnable { code: String },
    TotpDisable { code: String },
    Block { user_id: Id, on: bool },
    // v0.9.2
    /// Leíste hasta lo último de ese canal o privado (se guarda en el servidor).
    MarkRead { channel_id: Id },
    // ----- v0.9.4: ajustes nuevos y extras -----
    SetPrivacy(Privacy),
    /// Banner, color, "sobre mí" y pronombres.
    SetProfileExtra(ProfileExtra),
    /// Foto distinta en un servidor (None = la de siempre).
    SetGuildAvatar { guild_id: Id, avatar: Option<String> },
    /// Datos de emojis de servidor que no conoces (de otros servidores).
    EmojiLookup { ids: Vec<Id> },
    /// Dispositivos con la sesión abierta.
    Sessions,
    SessionRevoke { id: String },
    // ----- v0.9.14: imagen del servidor y de los grupos -----
    /// Imagen grande arriba de la lista de canales (None = quitar).
    GuildBanner { guild_id: Id, banner: Option<String> },
    GuildDescription { guild_id: Id, description: String },
    GroupIcon { channel_id: Id, icon: Option<String> },
    /// El dueño del grupo saca a alguien.
    GroupKick { channel_id: Id, user_id: Id },
    /// El dueño le pasa el grupo a otro miembro.
    GroupOwner { channel_id: Id, user_id: Id },
    /// Marcar como no leído desde ese mensaje (incluido).
    MarkUnread { channel_id: Id, message_id: Id },
    /// Ajustes que viajan con la cuenta (silencios y avisos), en JSON.
    SaveSynced { data: String },
    /// Ceder el servidor a otro miembro (solo el dueño).
    GuildTransfer { guild_id: Id, user_id: Id },
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", content = "d")]
pub enum ServerMsg {
    Ready {
        user: User,
        token: String,
        guilds: Vec<Guild>,
        #[serde(default)]
        friends: Vec<Friend>,
        #[serde(default)]
        dms: Vec<Dm>,
        #[serde(default)]
        status: Status,
        /// Verificación en 2 pasos activa.
        #[serde(default)]
        totp: bool,
        /// Gente que bloqueaste.
        #[serde(default)]
        blocked: Vec<User>,
        /// Mensajes sin leer de cuando no estabas (por canal y privado).
        #[serde(default)]
        unread: Vec<UnreadInfo>,
    },
    GuildAdded(Guild),
    /// Cambió el nombre, la invitación o los canales.
    GuildUpdated(Guild),
    /// Ya no estás en ese servidor (te sacaron, saliste o lo borraron).
    GuildRemoved { guild_id: Id, reason: String },
    ChannelCreated(Channel),
    ChannelDeleted { guild_id: Id, channel_id: Id },
    MemberJoined { guild_id: Id, user: User },
    MemberLeft { guild_id: Id, user_id: Id },
    Members { guild_id: Id, members: Vec<Member> },
    /// Alguien relacionado contigo (servidor o amigo) cambió de estado.
    Presence {
        user_id: Id,
        online: bool,
        #[serde(default)]
        status: Status,
    },
    /// Cambió su foto o su estado personalizado.
    UserUpdated(User),
    FriendUpdate(Friend),
    FriendRemoved { user_id: Id },
    DmOpened(Dm),
    History { channel_id: Id, before: Option<Id>, messages: Vec<Message> },
    Message(Message),
    /// Editado o con reacciones nuevas: reemplaza el mensaje completo.
    MessageUpdated(Message),
    MessageDeleted { channel_id: Id, message_id: Id },
    Typing { channel_id: Id, user: User },
    /// Entraste a un canal de voz: datos para la conexión de audio.
    /// `key` es la llave de cifrado de esta sesión en hexadecimal.
    VoiceReady { channel_id: Id, session: u32, key: String, udp_port: u16 },
    /// Quién está en un canal de voz (se manda a todo el servidor cuando cambia).
    VoiceMembers { channel_id: Id, members: Vec<VoiceMember> },
    /// Tu sesión de voz terminó (p. ej. entraste desde otro dispositivo).
    VoiceEnded { reason: String },
    /// Te están llamando por mensaje directo.
    CallRing { channel_id: Id, from: User },
    CallDeclined { channel_id: Id, by: User },
    /// Alguien de tu sala pide una imagen completa de tu video.
    VideoKeyframeRequest,
    Pins { channel_id: Id, messages: Vec<Message> },
    /// Una página de resultados; `total` cuenta todos los que coinciden.
    SearchResults {
        query: String,
        messages: Vec<Message>,
        #[serde(default)]
        total: u32,
        #[serde(default)]
        offset: u32,
    },
    ChannelUpdated(Channel),
    Profile {
        user: User,
        created_at: i64,
        mutual_guilds: Vec<String>,
        friend: Option<FriendState>,
        #[serde(default)]
        extra: ProfileExtra,
    },
    /// Cambiaron los roles, el apodo, el aislamiento o el silencio de un miembro.
    MemberUpdated { guild_id: Id, member: Member },
    Bans { guild_id: Id, bans: Vec<BanEntry> },
    /// Un moderador te movió a otro canal de voz: la app entra sola.
    VoiceMoved { channel_id: Id },
    Inbox { messages: Vec<Message> },
    /// Creaste un hilo: la app lo abre.
    ThreadOpened { channel_id: Id, thread: ThreadInfo },
    SoundPlayed {
        channel_id: Id,
        user_id: Id,
        sound_id: Id,
        /// Archivo del sonido (por si es de un servidor donde no estás).
        #[serde(default)]
        file: String,
    },
    Activity { user_id: Id, text: Option<String> },
    /// Ya no estás en ese grupo.
    DmRemoved { channel_id: Id },
    /// Secreto para la app de verificación (y el enlace otpauth para el QR).
    TotpSecret { secret: String, uri: String },
    /// Cambió algo de tu cuenta (verificación en 2 pasos, bloqueados).
    Account { totp: bool, blocked: Vec<User> },
    /// Aviso de que algo salió bien.
    Info { message: String },
    /// Leíste ese canal desde otro dispositivo.
    ReadAck { channel_id: Id },
    /// Tu privacidad o tu perfil completo (al entrar y cuando cambian).
    MyPrivacy(Privacy),
    /// Ajustes guardados en la cuenta (llega después de Ready; vacío si no hay).
    Synced { data: String },
    MyProfile(ProfileExtra),
    EmojiInfo { emojis: Vec<Emoji> },
    Sessions { list: Vec<SessionInfo> },
    Error { code: String, message: String },
    Pong,
}

mod chat;
mod people;
pub mod perm;
pub mod search;
mod settings;
mod templates;
mod text;

pub use chat::*;
pub use people::*;
pub use settings::*;
pub use templates::*;
pub use text::*;
