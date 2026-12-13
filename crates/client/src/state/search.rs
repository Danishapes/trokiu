//! Buscador de mensajes en la app: pide páginas al servidor, ordena y resalta
//! las palabras encontradas.

use super::*;
use proto::search;
use slint::Model;

#[derive(Default)]
pub(super) struct Search {
    /// Lo que se buscó (para pedir más páginas o cambiar el orden).
    query: String,
    where_: (Option<Id>, Option<Id>),
    /// 0 recientes · 1 antiguos · 2 relevancia
    order: u8,
    loaded: u32,
}

/// Minutos que la hora local va por delante de UTC.
fn tz_minutes() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

impl State {
    pub fn run_search(&mut self, query: &str) {
        let Some(ui) = self.ui() else { return };
        if search::parse(query).is_empty() {
            return self.toast("Escribe una palabra o un filtro (de:, en:, tiene:…) para buscar".into());
        }
        let where_ = match self.view {
            View::Guild(g) => (Some(g), None),
            View::Home => (None, self.current_dm),
        };
        if where_ == (None, None) {
            return;
        }
        self.search.query = query.trim().into();
        self.note_search(query.trim());
        self.search.where_ = where_;
        self.search.loaded = 0;
        ui.global::<AppState>().set_side_panel(2);
        ui.global::<AppState>().set_search_total(0);
        ui.global::<AppState>().set_search_more(false);
        self.m_search.set_vec(Vec::new());
        self.search_page(0);
    }

    /// Guarda la búsqueda en el historial (5 como mucho).
    fn note_search(&mut self, q: &str) {
        self.cfg.recent_searches.retain(|x| x != q);
        self.cfg.recent_searches.insert(0, q.to_owned());
        self.cfg.recent_searches.truncate(5);
        self.save_config();
        self.refresh_search_history();
    }

    pub(super) fn refresh_search_history(&self) {
        let Some(ui) = self.ui() else { return };
        let items: Vec<SharedString> = self.cfg.recent_searches.iter().map(|s| s.as_str().into()).collect();
        ui.global::<AppState>().set_search_history(ModelRc::new(VecModel::from(items)));
    }

    pub fn search_history_clear(&mut self) {
        self.cfg.recent_searches.clear();
        self.save_config();
        self.refresh_search_history();
    }

    pub fn search_order(&mut self, order: i32) {
        self.search.order = order.clamp(0, 2) as u8;
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_search_order(order);
        }
        if !self.search.query.is_empty() {
            let q = self.search.query.clone();
            self.run_search(&q);
        }
    }

    pub fn search_more(&mut self) {
        if !self.search.query.is_empty() {
            self.search_page(self.search.loaded);
        }
    }

    fn search_page(&mut self, offset: u32) {
        let Some(ui) = self.ui() else { return };
        ui.global::<AppState>().set_searching(true);
        let (guild_id, channel_id) = self.search.where_;
        self.send(ClientMsg::Search {
            guild_id,
            channel_id,
            query: self.search.query.clone(),
            offset,
            order: self.search.order,
            tz: tz_minutes(),
        });
    }

    pub(super) fn on_search_results(&mut self, query: &str, messages: &[Message], total: u32, offset: u32) {
        let Some(ui) = self.ui() else { return };
        // Respuesta de una búsqueda vieja: se ignora
        if query != self.search.query {
            return;
        }
        ui.global::<AppState>().set_searching(false);
        let q = search::parse(query);
        let items: Vec<MsgItem> = self.mini_items(messages).into_iter().map(|it| highlight(it, &q)).collect();
        if offset == 0 {
            self.m_search.set_vec(items);
        } else {
            for it in items {
                self.m_search.push(it);
            }
        }
        self.search.loaded = self.m_search.row_count() as u32;
        ui.global::<AppState>().set_search_total(total as i32);
        ui.global::<AppState>().set_search_more(self.search.loaded < total);
    }
}

/// Junta el texto del mensaje en un solo párrafo de palabras y marca las que coinciden.
fn highlight(mut it: MsgItem, q: &search::Query) -> MsgItem {
    const MAX_RUNS: usize = 90;
    let mut runs: Vec<RunItem> = Vec::new();
    for b in it.blocks.iter() {
        if b.kind == 5 {
            continue;
        }
        if b.simple || b.runs.row_count() == 0 {
            let words: Vec<&str> = b.plain.split_whitespace().collect();
            let n = words.len();
            runs.extend(words.into_iter().enumerate().map(|(i, w)| RunItem {
                text: w.into(),
                space: i + 1 < n,
                code: b.kind == 1,
                ..Default::default()
            }));
        } else {
            runs.extend(b.runs.iter());
        }
        if let Some(last) = runs.last_mut() {
            last.space = true;
        }
        if runs.len() >= MAX_RUNS {
            runs.truncate(MAX_RUNS);
            runs.push(RunItem { text: "…".into(), faint: true, ..Default::default() });
            break;
        }
    }
    for r in runs.iter_mut() {
        r.mark = !r.spoiler && !r.is_emoji && q.hits(&r.text);
    }
    if !runs.is_empty() {
        let block = TextBlock { kind: 0, runs: ModelRc::new(VecModel::from(runs)), plain: SharedString::new(), simple: false };
        it.blocks = ModelRc::new(VecModel::from(vec![block]));
    }
    it
}
