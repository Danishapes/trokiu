//! Sigue las llamadas de privados y grupos para dejar el aviso en el chat:
//! se crea al entrar el primero, anota a quien se une y se cierra al salir el último.

use std::collections::HashMap;

use tokio::sync::Mutex;
use trokiu_proto::{CallInfo, Id, ServerMsg, VoiceMember};

use crate::{App, db};

/// Llamadas abiertas: canal → (id del mensaje de aviso, datos).
#[derive(Default)]
pub struct CallLog {
    open: Mutex<HashMap<Id, (Id, CallInfo)>>,
}

/// Se llama cada vez que cambia quién está en la voz de un privado o grupo.
pub async fn track(app: &App, channel: Id, members: &[VoiceMember], audience: &[Id]) {
    let mut open = app.calls.open.lock().await;
    let out = match open.get_mut(&channel) {
        None => {
            let Some(first) = members.first() else { return };
            let info = CallInfo {
                started_by: first.user.id,
                joined: members.iter().map(|m| m.user.id).collect(),
                ended_at: None,
            };
            match db::call_start(&app.db, &first.user, channel, &info).await {
                Ok(m) => {
                    open.insert(channel, (m.id, info));
                    ServerMsg::Message(m)
                }
                Err(e) => {
                    tracing::warn!("no se pudo guardar el aviso de llamada: {}", e.msg);
                    return;
                }
            }
        }
        Some((id, info)) => {
            let mut changed = false;
            for m in members {
                if !info.joined.contains(&m.user.id) {
                    info.joined.push(m.user.id);
                    changed = true;
                }
            }
            if members.is_empty() {
                info.ended_at = Some(db::now_ms());
                changed = true;
            }
            if !changed {
                return;
            }
            let (id, info) = (*id, info.clone());
            if members.is_empty() {
                open.remove(&channel);
            }
            match db::call_update(&app.db, id, &info).await {
                Ok(m) => ServerMsg::MessageUpdated(m),
                Err(e) => {
                    tracing::warn!("no se pudo actualizar el aviso de llamada: {}", e.msg);
                    return;
                }
            }
        }
    };
    drop(open);
    app.hub.send_to(audience, &out);
}
