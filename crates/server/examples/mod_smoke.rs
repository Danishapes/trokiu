//! Prueba de roles, permisos y moderación (v0.6) contra un servidor local:
//!   mod_smoke 127.0.0.1:8721

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ChannelKind, ClientMsg, Guild, Overwrite, Role, ServerMsg, perm};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    // Respeta el anti-spam (5 por segundo)
    tokio::time::sleep(Duration::from_millis(220)).await;
}

async fn until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let msg = tokio::time::timeout(left, ws.next())
            .await
            .unwrap_or_else(|_| panic!("no llegó: {what}"))
            .expect("conexión cerrada")
            .unwrap();
        if let Message::Text(t) = msg {
            let m: ServerMsg = serde_json::from_str(t.as_str()).unwrap();
            if f(&m) {
                return m;
            }
            if let ServerMsg::Error { message, .. } = &m {
                panic!("error inesperado esperando {what}: {message}");
            }
        }
    }
}

fn err(code: &'static str) -> impl Fn(&ServerMsg) -> bool {
    move |m| matches!(m, ServerMsg::Error { code: c, .. } if c == code)
}

fn guild_upd(id: i64) -> impl Fn(&ServerMsg) -> bool {
    move |m| matches!(m, ServerMsg::GuildUpdated(g) if g.id == id)
}

async fn next_guild(ws: &mut Ws, what: &str, id: i64, f: impl Fn(&Guild) -> bool) -> Guild {
    match until(ws, what, |m| matches!(m, ServerMsg::GuildUpdated(g) if g.id == id && f(g))).await {
        ServerMsg::GuildUpdated(g) => g,
        _ => unreachable!(),
    }
}

/// Vacía lo que haya pendiente.
async fn drain(ws: &mut Ws) {
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(250), ws.next()).await {}
}

async fn account(host: &str, name: &str) -> (Ws, trokiu_proto::User) {
    let (mut ws, _) = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap();
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, .. } => (ws, user),
        _ => unreachable!(),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, _ana_u) = account(&host, &format!("mana{tag}")).await;
    let (mut beto, beto_u) = account(&host, &format!("mbeto{tag}")).await;
    let (mut carla, carla_u) = account(&host, &format!("mcarla{tag}")).await;
    let (mut deni, _deni_u) = account(&host, &format!("mdeni{tag}")).await;

    // ---- servidor con categorías ----
    send(&mut ana, ClientMsg::CreateGuild { name: "Moderación".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g) = until(&mut ana, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
        unreachable!()
    };
    assert_eq!(g.categories.len(), 2, "arranca con 2 categorías");
    assert!(g.channels.iter().all(|c| c.parent_id.is_some()), "canales dentro de categorías");
    assert_eq!(g.perms, perm::ALL, "el dueño puede todo");
    for ws in [&mut beto, &mut carla, &mut deni] {
        send(ws, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
        let ServerMsg::GuildAdded(mine) = until(ws, "dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
            unreachable!()
        };
        assert_eq!(mine.perms, perm::DEFAULT, "un miembro nuevo tiene los permisos de @everyone");
    }
    let general = g.channels.iter().find(|c| c.name == "general").unwrap().id;
    let voice = g.channels.iter().find(|c| c.kind == ChannelKind::Voice).unwrap().id;
    println!("✔ Servidor nuevo con categorías; miembros con permisos de @everyone");

    // ---- roles ----
    send(&mut beto, ClientMsg::RoleCreate { guild_id: g.id, name: "Hack".into() }).await;
    until(&mut beto, "sin permiso para roles", err("forbidden")).await;
    send(&mut ana, ClientMsg::RoleCreate { guild_id: g.id, name: "Mods".into() }).await;
    let g1 = next_guild(&mut ana, "rol creado", g.id, |g| g.roles.iter().any(|r| r.name == "Mods")).await;
    let mods = g1.roles.iter().find(|r| r.name == "Mods").unwrap().clone();
    let mod_perms = perm::KICK | perm::TIMEOUT | perm::MANAGE_MESSAGES | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS | perm::MANAGE_NICKS;
    send(
        &mut ana,
        ClientMsg::RoleUpdate {
            guild_id: g.id,
            role: Role { perms: mod_perms, color: 0x3BA55D, hoist: true, ..mods.clone() },
        },
    )
    .await;
    next_guild(&mut ana, "rol editado", g.id, |g| g.roles.iter().any(|r| r.id == mods.id && r.hoist && r.color == 0x3BA55D))
        .await;
    drain(&mut beto).await;
    send(&mut ana, ClientMsg::MemberRole { guild_id: g.id, user_id: beto_u.id, role_id: mods.id, on: true }).await;
    until(&mut carla, "todos ven el rol nuevo de Beto", |m| {
        matches!(m, ServerMsg::MemberUpdated { member, .. } if member.user.id == beto_u.id && member.roles.contains(&mods.id))
    })
    .await;
    next_guild(&mut beto, "Beto con permisos de mod", g.id, |g| g.perms & perm::KICK != 0).await;
    println!("✔ Crear rol, color, permisos y dárselo a alguien (solo quien gestiona roles)");

    // ---- jerarquía ----
    send(&mut ana, ClientMsg::RoleCreate { guild_id: g.id, name: "Jefes".into() }).await;
    let g2 = next_guild(&mut ana, "rol Jefes", g.id, |g| g.roles.iter().any(|r| r.name == "Jefes")).await;
    let jefes = g2.roles.iter().find(|r| r.name == "Jefes").unwrap().clone();
    send(&mut ana, ClientMsg::RoleMove { guild_id: g.id, role_id: jefes.id, up: true }).await;
    next_guild(&mut ana, "Jefes arriba", g.id, |g| g.roles.first().map(|r| r.id) == Some(jefes.id)).await;
    send(&mut beto, ClientMsg::Kick { guild_id: g.id, user_id: g.owner_id }).await;
    until(&mut beto, "no puede con el dueño", err("forbidden")).await;
    send(&mut carla, ClientMsg::Kick { guild_id: g.id, user_id: beto_u.id }).await;
    until(&mut carla, "Carla no puede expulsar", err("forbidden")).await;
    println!("✔ Orden de roles y jerarquía (nadie modera hacia arriba)");

    // ---- mensajes de otros ----
    drain(&mut carla).await;
    send(&mut carla, ClientMsg::Send { channel_id: general, content: "spam".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    let ServerMsg::Message(spam) = until(&mut carla, "mensaje de Carla", |m| matches!(m, ServerMsg::Message(_))).await
    else {
        unreachable!()
    };
    send(&mut beto, ClientMsg::DeleteMessage { message_id: spam.id }).await;
    until(&mut carla, "el mod borró el spam", |m| matches!(m, ServerMsg::MessageDeleted { message_id, .. } if *message_id == spam.id))
        .await;
    println!("✔ Un mod puede borrar mensajes de otros");

    // ---- aislamiento ----
    send(&mut beto, ClientMsg::Timeout { guild_id: g.id, user_id: carla_u.id, minutes: 5 }).await;
    until(&mut carla, "Carla aislada", |m| {
        matches!(m, ServerMsg::MemberUpdated { member, .. } if member.user.id == carla_u.id && member.timeout_until > 0)
    })
    .await;
    send(&mut carla, ClientMsg::Send { channel_id: general, content: "hola?".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    until(&mut carla, "no puede escribir aislada", err("timeout")).await;
    send(&mut carla, ClientMsg::VoiceJoin { channel_id: voice }).await;
    until(&mut carla, "ni entrar a la voz", err("timeout")).await;
    send(&mut beto, ClientMsg::Timeout { guild_id: g.id, user_id: carla_u.id, minutes: 0 }).await;
    until(&mut carla, "aislamiento quitado", |m| {
        matches!(m, ServerMsg::MemberUpdated { member, .. } if member.user.id == carla_u.id && member.timeout_until == 0)
    })
    .await;
    send(&mut carla, ClientMsg::Send { channel_id: general, content: "ya puedo".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    until(&mut carla, "vuelve a escribir", |m| matches!(m, ServerMsg::Message(x) if x.content == "ya puedo")).await;
    println!("✔ Aislar: sin escribir ni entrar a la voz, y quitarlo");

    // ---- apodos ----
    send(&mut carla, ClientMsg::SetNick { guild_id: g.id, user_id: carla_u.id, nick: "Carlita".into() }).await;
    until(&mut beto, "apodo visible", |m| {
        matches!(m, ServerMsg::MemberUpdated { member, .. } if member.nick.as_deref() == Some("Carlita"))
    })
    .await;
    send(&mut carla, ClientMsg::SetNick { guild_id: g.id, user_id: beto_u.id, nick: "tonto".into() }).await;
    until(&mut carla, "no cambia apodos ajenos", err("forbidden")).await;
    println!("✔ Apodos (el propio sí; el de otros solo con permiso)");

    // ---- canal privado ----
    let cat = g.categories[0].id;
    send(&mut ana, ClientMsg::CreateChannel { guild_id: g.id, name: "staff".into(), kind: ChannelKind::Text, parent_id: Some(cat) }).await;
    let g3 = next_guild(&mut ana, "canal staff", g.id, |g| g.channels.iter().any(|c| c.name == "staff")).await;
    let staff = g3.channels.iter().find(|c| c.name == "staff").unwrap().clone();
    assert_eq!(staff.parent_id, Some(cat));
    drain(&mut carla).await;
    drain(&mut beto).await;
    send(
        &mut ana,
        ClientMsg::ChannelEdit {
            channel_id: staff.id,
            name: "staff".into(),
            topic: "Solo para mods".into(),
            user_limit: 0,
            parent_id: Some(cat),
            overwrites: vec![
                Overwrite { role_id: 0, allow: 0, deny: perm::VIEW },
                Overwrite { role_id: mods.id, allow: perm::VIEW, deny: 0 },
            ],
            slowmode: 0,
        },
    )
    .await;
    next_guild(&mut carla, "Carla ya no ve #staff", g.id, |g| !g.channels.iter().any(|c| c.id == staff.id)).await;
    next_guild(&mut beto, "Beto sí ve #staff", g.id, |g| {
        g.channels.iter().any(|c| c.id == staff.id && c.topic == "Solo para mods")
    })
    .await;
    send(&mut carla, ClientMsg::History { channel_id: staff.id, before: None }).await;
    until(&mut carla, "sin acceso al privado", err("forbidden")).await;
    send(&mut beto, ClientMsg::Search { guild_id: Some(g.id), channel_id: None, query: "spam".into(), offset: 0, order: 0, tz: 0 }).await;
    until(&mut beto, "búsqueda", |m| matches!(m, ServerMsg::SearchResults { .. })).await;
    println!("✔ Canal privado por rol (los demás ni lo ven) y tema del canal");

    // ---- categorías y orden ----
    send(&mut ana, ClientMsg::CategoryCreate { guild_id: g.id, name: "Juegos".into() }).await;
    let g4 = next_guild(&mut ana, "categoría", g.id, |g| g.categories.iter().any(|c| c.name == "Juegos")).await;
    let juegos = g4.categories.iter().find(|c| c.name == "Juegos").unwrap().id;
    send(&mut ana, ClientMsg::CategoryMove { category_id: juegos, up: true }).await;
    next_guild(&mut ana, "categoría subida", g.id, |g| g.categories.get(1).map(|c| c.id) == Some(juegos)).await;
    send(&mut ana, ClientMsg::CategoryRename { category_id: juegos, name: "Gaming".into() }).await;
    next_guild(&mut ana, "categoría renombrada", g.id, |g| g.categories.iter().any(|c| c.name == "Gaming")).await;
    let before: Vec<i64> =
        g4.channels.iter().filter(|c| c.parent_id == Some(cat) && c.kind == ChannelKind::Text).map(|c| c.id).collect();
    send(&mut ana, ClientMsg::ChannelMove { channel_id: staff.id, up: true }).await;
    let g5 = next_guild(&mut ana, "canal subido", g.id, |_| true).await;
    let mut after: Vec<_> = g5.channels.iter().filter(|c| c.parent_id == Some(cat) && c.kind == ChannelKind::Text).collect();
    after.sort_by_key(|c| c.position);
    let after: Vec<i64> = after.iter().map(|c| c.id).collect();
    assert_eq!(after, vec![staff.id, before[0]], "staff quedó arriba de general");
    send(&mut ana, ClientMsg::CategoryDelete { category_id: juegos }).await;
    next_guild(&mut ana, "categoría borrada", g.id, |g| !g.categories.iter().any(|c| c.id == juegos)).await;
    send(&mut beto, ClientMsg::CategoryCreate { guild_id: g.id, name: "x".into() }).await;
    until(&mut beto, "sin gestionar canales", err("forbidden")).await;
    println!("✔ Categorías (crear, ordenar, renombrar, borrar) y ordenar canales");

    // ---- voz: límite, silencio de servidor, mover, desconectar ----
    let vch = g.channels.iter().find(|c| c.id == voice).unwrap();
    send(
        &mut ana,
        ClientMsg::ChannelEdit {
            channel_id: voice,
            name: vch.name.clone(),
            topic: String::new(),
            user_limit: 1,
            parent_id: vch.parent_id,
            overwrites: vec![],
            slowmode: 0,
        },
    )
    .await;
    next_guild(&mut ana, "límite 1", g.id, |g| g.channels.iter().any(|c| c.id == voice && c.user_limit == 1)).await;
    drain(&mut carla).await;
    send(&mut carla, ClientMsg::VoiceJoin { channel_id: voice }).await;
    until(&mut carla, "Carla en la voz", |m| matches!(m, ServerMsg::VoiceReady { .. })).await;
    send(&mut deni, ClientMsg::VoiceJoin { channel_id: voice }).await;
    until(&mut deni, "lleno", err("full")).await;
    println!("✔ Límite de gente en un canal de voz");

    send(&mut beto, ClientMsg::ServerMute { guild_id: g.id, user_id: carla_u.id, on: true }).await;
    until(&mut carla, "silenciada por el servidor", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.iter().any(|v| v.user.id == carla_u.id && v.server_mute))
    })
    .await;
    send(&mut beto, ClientMsg::ServerDeafen { guild_id: g.id, user_id: carla_u.id, on: true }).await;
    until(&mut beto, "sin permiso para ensordecer", err("forbidden")).await;
    send(&mut beto, ClientMsg::ServerMute { guild_id: g.id, user_id: carla_u.id, on: false }).await;
    until(&mut carla, "ya no silenciada", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.iter().any(|v| v.user.id == carla_u.id && !v.server_mute))
    })
    .await;
    println!("✔ Silenciar en el servidor (y sin permiso, no se puede ensordecer)");

    send(&mut ana, ClientMsg::CreateChannel { guild_id: g.id, name: "Otra sala".into(), kind: ChannelKind::Voice, parent_id: None }).await;
    let g6 = next_guild(&mut ana, "otra sala", g.id, |g| g.channels.iter().any(|c| c.name == "Otra sala")).await;
    let otra = g6.channels.iter().find(|c| c.name == "Otra sala").unwrap().id;
    send(&mut beto, ClientMsg::VoiceMove { user_id: carla_u.id, channel_id: otra }).await;
    until(&mut carla, "la movieron", |m| matches!(m, ServerMsg::VoiceMoved { channel_id } if *channel_id == otra)).await;
    send(&mut carla, ClientMsg::VoiceJoin { channel_id: otra }).await;
    until(&mut carla, "entra a la otra sala", |m| matches!(m, ServerMsg::VoiceReady { channel_id, .. } if *channel_id == otra)).await;
    send(&mut beto, ClientMsg::VoiceKick { user_id: carla_u.id }).await;
    until(&mut carla, "desconectada", |m| matches!(m, ServerMsg::VoiceEnded { .. })).await;
    println!("✔ Mover a otra sala y desconectar de la voz");

    // ---- @everyone sin escribir ----
    send(&mut ana, ClientMsg::EveryonePerms { guild_id: g.id, perms: perm::DEFAULT & !perm::SEND }).await;
    next_guild(&mut deni, "Deni sin escribir", g.id, |g| g.perms & perm::SEND == 0).await;
    send(&mut deni, ClientMsg::Send { channel_id: general, content: "x".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    until(&mut deni, "no puede escribir", err("forbidden")).await;
    send(&mut ana, ClientMsg::EveryonePerms { guild_id: g.id, perms: perm::DEFAULT }).await;
    next_guild(&mut deni, "Deni escribe otra vez", g.id, |g| g.perms & perm::SEND != 0).await;
    println!("✔ Permisos de @everyone");

    // ---- banear ----
    send(&mut beto, ClientMsg::Ban { guild_id: g.id, user_id: carla_u.id, reason: "x".into() }).await;
    until(&mut beto, "Beto no banea", err("forbidden")).await;
    send(&mut ana, ClientMsg::Ban { guild_id: g.id, user_id: carla_u.id, reason: "Spam".into() }).await;
    until(&mut carla, "baneada", |m| matches!(m, ServerMsg::GuildRemoved { guild_id, .. } if *guild_id == g.id)).await;
    until(&mut ana, "lista de baneos", |m| {
        matches!(m, ServerMsg::Bans { bans, .. } if bans.iter().any(|b| b.user.id == carla_u.id && b.reason == "Spam"))
    })
    .await;
    send(&mut carla, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut carla, "no puede volver", err("forbidden")).await;
    send(&mut ana, ClientMsg::Unban { guild_id: g.id, user_id: carla_u.id }).await;
    until(&mut ana, "desbaneada", |m| matches!(m, ServerMsg::Bans { bans, .. } if bans.is_empty())).await;
    send(&mut carla, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut carla, "vuelve a entrar", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    println!("✔ Banear (no puede volver) y quitar el baneo");

    // ---- borrar rol ----
    send(&mut ana, ClientMsg::RoleDelete { guild_id: g.id, role_id: mods.id }).await;
    next_guild(&mut beto, "Beto pierde lo de mod", g.id, |g| g.perms & perm::KICK == 0 && !g.channels.iter().any(|c| c.id == staff.id))
        .await;
    let _ = guild_upd(g.id);
    println!("✔ Borrar un rol quita sus permisos y sus canales");

    println!("MODERACIÓN: TODO BIEN ✅");
}
