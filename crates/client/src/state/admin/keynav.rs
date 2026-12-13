//! Moverse con el teclado: Alt+↑/↓ cambia de canal o privado; con Shift salta
//! al siguiente que tenga mensajes sin leer.

use super::*;
use slint::Model;

impl State {
    /// Ctrl+Alt+↑/↓: servidor anterior o siguiente de la barra izquierda.
    pub fn step_guild(&mut self, dir: i32) {
        let list: Vec<(Id, bool)> = self.m_guilds.iter().map(|g| (g.id as Id, false)).collect();
        let cur = match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        };
        if let Some(id) = pick(&list, cur, dir, false) {
            self.open_guild(id);
        }
    }

    pub fn step_chat(&mut self, dir: i32, unread_only: bool) {
        match self.view {
            View::Guild(_) => {
                let list: Vec<(Id, bool)> = self
                    .adm
                    .m_side
                    .iter()
                    .filter(|s| s.kind == 1)
                    .map(|s| (s.id as Id, s.unread || s.mentions > 0))
                    .collect();
                if let Some(id) = pick(&list, self.cur_channel, dir, unread_only) {
                    self.select_channel(Some(id));
                }
            }
            View::Home => {
                let list: Vec<(Id, bool)> = self
                    .dms
                    .iter()
                    .filter(|d| self.dm_visible(d))
                    .map(|d| (d.channel_id, self.badge_for(d.channel_id) > 0))
                    .collect();
                if let Some(id) = pick(&list, self.current_dm, dir, unread_only) {
                    self.open_dm(Some(id));
                }
            }
        }
    }
}

/// El siguiente de la lista hacia `dir` (sin leer: da la vuelta buscando).
fn pick(list: &[(Id, bool)], cur: Option<Id>, dir: i32, unread_only: bool) -> Option<Id> {
    let n = list.len() as i32;
    if n == 0 {
        return None;
    }
    let start = cur.and_then(|c| list.iter().position(|(id, _)| *id == c)).map_or(if dir > 0 { -1 } else { n }, |p| p as i32);
    for k in 1..=n {
        let raw = start + dir * k;
        if !unread_only && !(0..n).contains(&raw) {
            return None;
        }
        let (id, unread) = list[raw.rem_euclid(n) as usize];
        if Some(id) != cur && (!unread_only || unread) {
            return Some(id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn steps_and_unread_jumps() {
        let l = [(1, false), (2, true), (3, false), (4, true)];
        assert_eq!(pick(&l, Some(1), 1, false), Some(2));
        assert_eq!(pick(&l, Some(4), 1, false), None, "no da la vuelta");
        assert_eq!(pick(&l, Some(2), -1, false), Some(1));
        assert_eq!(pick(&l, Some(4), 1, true), Some(2), "sin leer: da la vuelta");
        assert_eq!(pick(&l, None, 1, false), Some(1));
        assert_eq!(pick(&[], None, 1, false), None);
    }
}
