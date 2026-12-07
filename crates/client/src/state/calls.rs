//! Llamadas en privados y grupos:
//! - panel de la llamada arriba del chat: quién está, a quién le suena, quién habla;
//! - quien llama oye el "tuu… tuu…" hasta que contestan;
//! - si nadie contesta en 45 s, se cuelga sola;
//! - avisos en el chat: "inició una llamada que duró 5 minutos", "llamada perdida".

use trokiu_proto::CallInfo;

use super::*;
use crate::CallPerson;

/// Si nadie contesta en este tiempo, la llamada se cuelga sola.
const NO_ANSWER: Duration = Duration::from_secs(45);

pub(super) struct Calls {
    /// Llamada que hiciste y que nadie ha contestado todavía.
    outgoing: Option<Id>,
    ringback: Timer,
    m_people: Rc<VecModel<CallPerson>>,
}

impl Calls {
    pub fn new() -> Self {
        Self { outgoing: None, ringback: Timer::default(), m_people: model() }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<AppState>().set_call_people(ModelRc::from(self.m_people.clone()));
    }
}

impl State {
    /// ¿Es un privado o un grupo? (ahí las llamadas suenan y dejan aviso)
    fn is_call_channel(&self, ch: Id) -> bool {
        matches!(self.channel_name(ch), Some((_, ChannelKind::Dm, None)))
    }

    fn others_in_voice(&self, ch: Id) -> bool {
        let me = self.me_id().unwrap_or(0);
        self.voice_members.get(&ch).is_some_and(|l| l.iter().any(|m| m.user.id != me))
    }

    /// Gente del privado o grupo (sin contarte a ti).
    fn call_audience(&self, ch: Id) -> Vec<User> {
        let me = self.me_id().unwrap_or(0);
        match self.dms.iter().find(|d| d.channel_id == ch) {
            Some(d) => match &d.group {
                Some(g) => g.members.iter().filter(|u| u.id != me).cloned().collect(),
                None => vec![d.user.clone()],
            },
            None => Vec::new(),
        }
    }

    /// Entraste a la voz de un privado o grupo donde no había nadie: empieza a sonar.
    pub(super) fn maybe_start_calling(&mut self, ch: Id) {
        if !self.is_call_channel(ch) || self.others_in_voice(ch) {
            return;
        }
        self.calls.outgoing = Some(ch);
        notify::ringback();
        self.calls.ringback.start(TimerMode::Repeated, Duration::from_millis(3000), notify::ringback);
        Timer::single_shot(NO_ANSWER, move || {
            with(|s| s.no_answer(ch));
        });
        self.refresh_call_panel();
    }

    fn no_answer(&mut self, ch: Id) {
        if self.calls.outgoing != Some(ch) {
            return;
        }
        self.stop_calling();
        if self.my_voice == Some(ch) && !self.others_in_voice(ch) {
            let who = self.channel_name(ch).map(|c| c.0).unwrap_or_default();
            self.leave_voice();
            self.toast(format!("{who} no contestó"));
        }
    }

    /// Deja de sonar el "tuu… tuu…" (contestaron, colgaste o no contestó nadie).
    pub(super) fn stop_calling(&mut self) {
        if self.calls.outgoing.take().is_some() {
            self.calls.ringback.stop();
        }
    }

    /// Cambió quién está en la voz de un canal.
    pub(super) fn call_members_changed(&mut self, ch: Id) {
        if self.calls.outgoing == Some(ch) && self.others_in_voice(ch) {
            // Contestaron
            self.stop_calling();
        }
        self.refresh_call_panel();
    }

    /// Panel de la llamada del privado o grupo que tienes abierto.
    pub(super) fn refresh_call_panel(&self) {
        let Some(ui) = self.ui() else { return };
        let st = ui.global::<AppState>();
        let open = match self.view {
            View::Home => self.current_dm,
            View::Guild(_) => None,
        };
        let Some(ch) = open else {
            st.set_call_here(false);
            return;
        };
        let members = self.voice_members.get(&ch).cloned().unwrap_or_default();
        let joined = self.my_voice == Some(ch);
        if members.is_empty() && !joined {
            st.set_call_here(false);
            self.calls.m_people.set_vec(Vec::new());
            return;
        }
        let me = self.me_id().unwrap_or(0);
        let face = |u: &User, speaking: bool, muted: bool, deafened: bool, waiting: bool| {
            let known = self.users.get(&u.id).unwrap_or(u);
            let (avatar, has_avatar) = self.avatar_of(u.id);
            CallPerson {
                id: u.id as i32,
                name: known.username.as_str().into(),
                initial: initial(&known.username).into(),
                color: color_for(&known.username),
                avatar,
                has_avatar,
                speaking,
                muted,
                deafened,
                waiting,
            }
        };
        let mut people: Vec<CallPerson> = members
            .iter()
            .map(|m| face(&m.user, self.speaking.contains(&m.user.id), m.muted || m.server_mute, m.deafened || m.server_deaf, false))
            .collect();
        // Acabas de entrar y el servidor todavía no te cuenta
        if joined && !members.iter().any(|m| m.user.id == me) {
            if let Some(u) = self.me.clone() {
                people.insert(0, face(&u, false, self.muted, self.deafened, false));
            }
        }
        // Te están llamando y no has entrado: tú también sales (te está sonando)
        if !joined {
            if let Some(u) = self.me.clone() {
                people.push(face(&u, false, false, false, true));
            }
        }
        // A quien todavía no entra le está sonando
        for u in self.call_audience(ch) {
            if !members.iter().any(|m| m.user.id == u.id) {
                people.push(face(&u, false, false, false, true));
            }
        }
        let others = members.iter().any(|m| m.user.id != me);
        // 1 llamando (suena) · 2 hablando · 3 en curso sin ti · 4 solo tú (el otro se fue)
        let phase = if !joined {
            3
        } else if others {
            2
        } else if self.calls.outgoing == Some(ch) {
            1
        } else {
            4
        };
        st.set_call_phase(phase);
        st.set_call_has_video(members.iter().any(|m| m.camera || m.screen));
        self.calls.m_people.set_vec(people);
        st.set_call_here(true);
    }

    /// Texto del aviso de llamada en el chat.
    pub(super) fn fill_call_note(&self, it: &mut MsgItem, m: &Message, c: &CallInfo) {
        let me = self.me_id().unwrap_or(0);
        let starter = if c.started_by == me { "Tú".to_string() } else { m.author.username.clone() };
        let (text, missed, live) = match c.ended_at {
            None => {
                let text = if c.started_by == me { "Iniciaste una llamada.".to_string() } else { format!("{starter} inició una llamada.") };
                (text, false, self.my_voice != Some(m.channel_id))
            }
            Some(_) if c.missed() && c.started_by != me => (format!("Llamada perdida de {starter}."), true, false),
            Some(_) if c.missed() => {
                let who = self.channel_name(m.channel_id).map(|x| x.0).unwrap_or_default();
                (format!("Llamaste a {who} y no contestó."), false, false)
            }
            Some(end) => {
                let lasted = call_length(end - m.created_at);
                let text = if c.started_by == me {
                    format!("Iniciaste una llamada que duró {lasted}.")
                } else {
                    format!("{starter} inició una llamada que duró {lasted}.")
                };
                (text, false, false)
            }
        };
        it.call = true;
        it.call_text = text.into();
        it.call_missed = missed;
        it.call_live = live;
        it.grouped = false;
    }
}

/// "unos segundos", "1 minuto", "12 minutos", "1 hora y 5 minutos".
fn call_length(ms: i64) -> String {
    let min = (ms / 60_000).max(0);
    match (min / 60, min % 60) {
        (0, 0) => "unos segundos".into(),
        (0, 1) => "1 minuto".into(),
        (0, m) => format!("{m} minutos"),
        (h, 0) => format!("{h} hora{}", if h == 1 { "" } else { "s" }),
        (h, m) => format!("{h} hora{} y {m} minuto{}", if h == 1 { "" } else { "s" }, if m == 1 { "" } else { "s" }),
    }
}

#[cfg(test)]
mod tests {
    use super::call_length;

    #[test]
    fn call_lengths() {
        assert_eq!(call_length(20_000), "unos segundos");
        assert_eq!(call_length(60_000), "1 minuto");
        assert_eq!(call_length(5 * 60_000 + 30_000), "5 minutos");
        assert_eq!(call_length(60 * 60_000), "1 hora");
        assert_eq!(call_length(125 * 60_000), "2 horas y 5 minutos");
    }
}
