//! Panel "Activo ahora" de la página de amigos: quién está jugando o en una sala de voz.

use super::*;

impl State {
    /// Rehace la lista: primero los que están en voz, luego los que juegan.
    pub(super) fn refresh_active_now(&self) {
        let mut rows: Vec<(u8, PersonItem)> = Vec::new();
        for f in self.friends.iter().filter(|f| f.state == FriendState::Friend) {
            let id = f.user.id;
            let st = self.user_status(id);
            if st == Status::Offline {
                continue;
            }
            let room = self
                .voice_members
                .iter()
                .find(|(_, list)| list.iter().any(|m| m.user.id == id))
                .and_then(|(ch, list)| self.channel_name(*ch).map(|(name, _, g)| (name, g, list.len())));
            let game = self.v8.activities.get(&id);
            let (rank, line, badge) = match (&room, game) {
                (Some((name, g, n)), _) => {
                    let place = match g.and_then(|g| self.guild(g)) {
                        Some(g) => format!("En voz: {name} · {}", g.name),
                        None => format!("En llamada con {name}"),
                    };
                    let extra = game.map(|g| format!(" · Jugando a {g}")).unwrap_or_default();
                    (0, format!("{place}{extra}"), if *n > 1 { format!("{n} en la sala") } else { String::new() })
                }
                (None, Some(g)) => (1, format!("Jugando a {g}"), String::new()),
                (None, None) => continue,
            };
            // tag: 0 en voz · 1 jugando (elige el ícono de la tarjeta)
            let mut p = self.person(&f.user, st, rank as i32, 0, 0);
            p.status_text = line.into();
            p.badge_text = badge.into();
            rows.push((rank, p));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
        self.m_f_active.set_vec(rows.into_iter().map(|(_, p)| p).collect::<Vec<_>>());
    }
}
