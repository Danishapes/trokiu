//! v0.9.5: plantillas para crear servidor y novedades de cada versión.

use slint::Model;

use super::*;
use crate::{Extras, NewsItem, TemplateItem, changelog};

pub(super) struct Extras95;

impl Extras95 {
    /// Llena las plantillas y las novedades, y decide si sale la hoja de "lo nuevo".
    pub fn attach(ui: &AppWindow, cfg: &Config, had_session: bool) {
        let g = ui.global::<Extras>();
        let templates: Vec<TemplateItem> = proto::TEMPLATES
            .iter()
            .map(|t| TemplateItem {
                key: t.key.into(),
                name: t.name.into(),
                desc: t.desc.into(),
                detail: template_detail(t).into(),
            })
            .collect();
        g.set_templates(ModelRc::new(VecModel::from(templates)));
        let news: Vec<NewsItem> = changelog::RELEASES
            .iter()
            .map(|r| NewsItem {
                version: r.version.into(),
                date: r.date.into(),
                title: r.title.into(),
                items: ModelRc::new(VecModel::from(r.items.iter().map(|s| SharedString::from(*s)).collect::<Vec<_>>())),
            })
            .collect();
        g.set_news(ModelRc::new(VecModel::from(news)));
        g.set_news_open(should_show_news(cfg.seen_version.as_deref(), had_session));
    }
}

/// "3 categorías · 5 canales de texto · 3 de voz"
fn template_detail(t: &proto::GuildTemplate) -> String {
    let all = t.categories.iter().flat_map(|(_, chans)| chans.iter());
    let voice = all.clone().filter(|(_, k)| *k == ChannelKind::Voice).count();
    let text = all.count() - voice;
    let text = if text == 1 { "1 canal de texto".to_string() } else { format!("{text} canales de texto") };
    format!("{} categorías · {text} · {voice} de voz", t.categories.len())
}

/// Sale la hoja si esta versión es nueva para ti. En una instalación nueva (sin
/// sesión guardada) no: ahí no hay nada "nuevo" que contar.
fn should_show_news(seen: Option<&str>, had_session: bool) -> bool {
    match seen {
        Some(v) => changelog::worth_showing(changelog::RELEASES, v),
        None => had_session,
    }
}

impl State {
    /// Plantilla elegida en la ventana de crear servidor.
    pub(super) fn guild_template(&self) -> String {
        let Some(ui) = self.ui() else { return String::new() };
        let g = ui.global::<Extras>();
        let i = g.get_template().max(0) as usize;
        g.get_templates().row_data(i).map(|t| t.key.to_string()).unwrap_or_default()
    }

    /// Ya viste las novedades de esta versión.
    pub fn news_seen(&mut self) {
        if let Some(ui) = self.ui() {
            ui.global::<Extras>().set_news_open(false);
        }
        self.cfg.seen_version = Some(changelog::CURRENT.into());
        self.save_config();
    }

    /// En una instalación nueva se marca la versión como vista sin mostrar nada
    /// (si no, al entrar por primera vez y reabrir, saldría la hoja).
    pub(super) fn mark_news_if_fresh(&mut self, had_session: bool) {
        if self.cfg.seen_version.is_none() && !had_session {
            self.cfg.seen_version = Some(changelog::CURRENT.into());
            self.save_config();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_shows_once_per_version_and_not_on_fresh_install() {
        assert!(!should_show_news(None, false), "instalación nueva");
        assert!(should_show_news(None, true), "venía de una versión sin novedades");
        assert!(should_show_news(Some("0.9.4"), true));
        assert!(!should_show_news(Some(changelog::CURRENT), true));
    }

    #[test]
    fn template_detail_counts_channels() {
        assert_eq!(template_detail(proto::template("")), "2 categorías · 1 canal de texto · 1 de voz");
        assert_eq!(template_detail(proto::template("gaming")), "3 categorías · 5 canales de texto · 3 de voz");
    }
}
