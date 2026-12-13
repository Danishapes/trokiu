//! Mensajes sin leer guardados en el servidor (no se pierden al cerrar la app)
//! y los privados con mensajes nuevos en la barra izquierda.

use trokiu_proto::UnreadInfo;

use super::*;

/// Cuántos privados con mensajes nuevos caben en la barra izquierda.
const RAIL_MAX: usize = 5;

pub(super) struct Reads {
    /// Canales leídos que falta avisar al servidor (se mandan juntos).
    to_mark: HashSet<Id>,
    /// Marcado como no leído a mano: no se vuelve a leer solo mientras sigas ahí.
    pub hold: Option<Id>,
    /// Chat con la barra "N mensajes nuevos" a la vista.
    pub new_bar: Option<Id>,
    timer: Timer,
    m_rail: Rc<VecModel<PersonItem>>,
}

impl Reads {
    pub fn new() -> Self {
        Self { to_mark: HashSet::new(), hold: None, new_bar: None, timer: Timer::default(), m_rail: model() }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<AppState>().set_rail_dms(ModelRc::from(self.m_rail.clone()));
    }
}

impl State {
    /// Al entrar: lo que llegó mientras no estabas.
    pub(super) fn load_unread(&mut self, list: Vec<UnreadInfo>) {
        self.unread.clear();
        for u in list.into_iter().filter(|u| u.count > 0) {
            // En privados todo cuenta como mención (sale el número)
            let is_dm = self.dms.iter().any(|d| d.channel_id == u.channel_id);
            let count = u.count as i32;
            self.unread.insert(u.channel_id, Unread { count, mentions: if is_dm { count } else { u.mentions as i32 } });
        }
    }

    /// Lo estás viendo: queda leído aquí y, un momento después, en el servidor.
    pub(super) fn read_now(&mut self, ch: Id) {
        if self.reads.hold == Some(ch) {
            return;
        }
        self.unread.remove(&ch);
        self.reads.to_mark.insert(ch);
        if !self.reads.timer.running() {
            self.reads.timer.start(TimerMode::SingleShot, Duration::from_millis(700), || {
                with(|s| s.flush_reads());
            });
        }
    }

    fn flush_reads(&mut self) {
        for channel_id in std::mem::take(&mut self.reads.to_mark) {
            self.send(ClientMsg::MarkRead { channel_id });
        }
    }

    /// Lo leíste en otro dispositivo.
    pub(super) fn read_elsewhere(&mut self, ch: Id) {
        if self.unread.remove(&ch).is_some() {
            self.refresh_guilds();
            self.refresh_sidebar();
            self.refresh_dms();
            self.refresh_badges();
        }
    }

    /// Privados con mensajes nuevos, arriba en la barra izquierda.
    /// Devuelve lo que no cupo (eso se suma en el botón de inicio).
    pub(super) fn refresh_rail_dms(&self) -> i32 {
        let with_news: Vec<&Dm> = self.dms.iter().filter(|d| self.badge_for(d.channel_id) > 0).collect();
        let hidden = with_news.iter().skip(RAIL_MAX).map(|d| self.badge_for(d.channel_id)).sum();
        let items: Vec<PersonItem> = with_news
            .into_iter()
            .take(RAIL_MAX)
            .map(|d| match &d.group {
                Some(g) => self.group_person(d, g),
                None => self.person(&d.user, self.user_status(d.user.id), 0, d.channel_id, self.badge_for(d.channel_id)),
            })
            .map(|mut p| {
                p.unread = self.badge_for(p.channel as Id);
                p
            })
            .collect();
        self.reads.m_rail.set_vec(items);
        hidden
    }
}
