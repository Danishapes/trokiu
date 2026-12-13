//! v0.6: menús de clic derecho, roles y permisos, barra lateral con
//! categorías, lista de miembros por rol, ajustes del servidor y edición de canales.

use proto::{BanEntry, Overwrite, Role, perm};
use slint::Model;

use super::*;
use crate::{CtxItem, MemberGroup, PermItem, RoleItem, SideItem};

mod ctx_menu;
mod ctx_actions;
mod guild_settings;
mod channel_edit;
mod keynav;

/// A qué apunta el menú de clic derecho abierto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CtxTarget {
    User(Id),
    Channel(Id),
    Category(Id),
    Guild(Id),
    Message(Id),
    /// Un privado o grupo de la lista (id del canal).
    Dm(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) enum CtxPage {
    #[default]
    Main,
    Roles,
    Move,
    Timeout,
    Notify,
    /// Silenciar por un tiempo (canal o servidor).
    Mute,
}

pub(super) enum Prompt {
    Nick { guild: Id, user: Id },
    Ban { guild: Id, user: Id },
    NewCategory(Id),
    RenameCategory(Id),
    DeleteChannel(Id),
    DeleteCategory(Id),
    Kick { guild: Id, user: Id },
    ThreadName(Id),
    EmojiName { guild: Id, path: std::path::PathBuf },
    SoundName { guild: Id, path: std::path::PathBuf },
    GroupLeave(Id),
    GroupRename(Id),
    Block(Id),
    Transfer { guild: Id, user: Id },
    GroupKick { channel: Id, user: Id },
}

pub(super) struct Admin {
    ctx: Option<(CtxTarget, f32, f32)>,
    page: CtxPage,
    prompt: Option<Prompt>,
    /// Categoría del próximo canal que se cree.
    pub create_parent: Option<Id>,
    gs_guild: Option<Id>,
    /// Rol en edición (0 = @everyone).
    gs_role: Option<Id>,
    gs_perms: u64,
    /// Después de "Crear rol", elegir el rol nuevo cuando llegue.
    gs_pick_new: bool,
    bans: Vec<BanEntry>,
    ce_channel: Option<Id>,
    ce_roles: HashSet<Id>,
    tick: Timer,
    m_side: Rc<VecModel<SideItem>>,
    m_groups: Rc<VecModel<MemberGroup>>,
    m_ctx: Rc<VecModel<CtxItem>>,
    m_gs_roles: Rc<VecModel<RoleItem>>,
    m_gs_perms: Rc<VecModel<PermItem>>,
    m_gs_members: Rc<VecModel<PersonItem>>,
    m_gs_bans: Rc<VecModel<PersonItem>>,
    m_ce_roles: Rc<VecModel<RoleItem>>,
}

impl Admin {
    pub fn new() -> Self {
        Self {
            ctx: None,
            page: CtxPage::Main,
            prompt: None,
            create_parent: None,
            gs_guild: None,
            gs_role: None,
            gs_perms: 0,
            gs_pick_new: false,
            bans: Vec::new(),
            ce_channel: None,
            ce_roles: HashSet::new(),
            tick: Timer::default(),
            m_side: model(),
            m_groups: model(),
            m_ctx: model(),
            m_gs_roles: model(),
            m_gs_perms: model(),
            m_gs_members: model(),
            m_gs_bans: model(),
            m_ce_roles: model(),
        }
    }

    pub fn attach(&self, ui: &AppWindow) {
        ui.global::<AppState>().set_side_items(ModelRc::from(self.m_side.clone()));
        ui.global::<AppState>().set_member_groups(ModelRc::from(self.m_groups.clone()));
        ui.global::<AppState>().set_ctx_items(ModelRc::from(self.m_ctx.clone()));
        ui.global::<AppState>().set_gs_roles(ModelRc::from(self.m_gs_roles.clone()));
        ui.global::<AppState>().set_gs_perms(ModelRc::from(self.m_gs_perms.clone()));
        ui.global::<AppState>().set_gs_members(ModelRc::from(self.m_gs_members.clone()));
        ui.global::<AppState>().set_gs_bans(ModelRc::from(self.m_gs_bans.clone()));
        ui.global::<AppState>().set_ce_roles(ModelRc::from(self.m_ce_roles.clone()));
        // Reloj de la sala de voz y fin del aislamiento
        self.tick.start(TimerMode::Repeated, Duration::from_secs(1), || {
            with(|s| s.tick());
        });
    }
}

fn rgb(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn to_rgb(c: Color) -> u32 {
    ((c.red() as u32) << 16) | ((c.green() as u32) << 8) | c.blue() as u32
}

fn ctx(id: &str, label: &str, kind: i32) -> CtxItem {
    CtxItem { id: id.into(), label: label.into(), kind, checked: false, dot: Color::from_argb_u8(0, 0, 0, 0) }
}

fn sep() -> CtxItem {
    ctx("", "", 3)
}

fn check(id: &str, label: &str, on: bool) -> CtxItem {
    CtxItem { checked: on, ..ctx(id, label, 2) }
}

fn elapsed(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl State {
    // ---------- permisos vistos desde la app ----------

    pub(super) fn gperms(&self, g: Id) -> u64 {
        self.guild(g).map(|g| g.perms).unwrap_or(0)
    }

    pub(super) fn cperms(&self, c: Id) -> u64 {
        self.guilds.iter().flat_map(|g| g.channels.iter()).find(|x| x.id == c).map(|x| x.perms).unwrap_or(0)
    }

    fn cur_guild(&self) -> Option<Id> {
        match self.view {
            View::Guild(g) => Some(g),
            View::Home => None,
        }
    }

    fn member(&self, g: Id, u: Id) -> Option<&Member> {
        self.members.get(&g)?.iter().find(|m| m.user.id == u)
    }

    /// Posición del rol más alto (el dueño, por encima de todo).
    fn top(&self, g: Id, u: Id) -> i32 {
        let Some(guild) = self.guild(g) else { return -1 };
        if guild.owner_id == u {
            return i32::MAX;
        }
        let Some(m) = self.member(g, u) else { return 0 };
        guild.roles.iter().filter(|r| m.roles.contains(&r.id)).map(|r| r.position).max().unwrap_or(0)
    }

    fn outranks(&self, g: Id, target: Id) -> bool {
        let Some(me) = self.me_id() else { return false };
        let owner = self.guild(g).map(|x| x.owner_id);
        Some(target) != owner && me != target && (owner == Some(me) || self.top(g, me) > self.top(g, target))
    }

    /// Apodo en el servidor, o el nombre de usuario.
    pub(super) fn display_name(&self, g: Option<Id>, u: Id, fallback: &str) -> String {
        if let Some(n) = g.and_then(|g| self.member(g, u)).and_then(|m| m.nick.clone()) {
            return n;
        }
        self.users.get(&u).map(|x| x.username.clone()).unwrap_or_else(|| fallback.to_owned())
    }

    /// Color del rol más alto que tenga color.
    pub(super) fn role_color(&self, g: Id, u: Id) -> Option<Color> {
        // Accesibilidad: nombres sin el color del rol
        if self.cfg.no_role_colors {
            return None;
        }
        let guild = self.guild(g)?;
        let m = self.member(g, u)?;
        guild.roles.iter().filter(|r| r.color != 0 && m.roles.contains(&r.id)).max_by_key(|r| r.position).map(|r| rgb(r.color))
    }

    fn timed_out_until(&self, g: Id) -> i64 {
        let Some(me) = self.me_id() else { return 0 };
        self.member(g, me).map(|m| m.timeout_until).filter(|&t| t > now_ms()).unwrap_or(0)
    }

    // ---------- reloj (cada segundo) ----------

    fn tick(&mut self) {
        let Some(ui) = self.ui() else { return };
        if let (Some(ch), Some(me)) = (self.my_voice, self.me_id()) {
            let since = self.voice_members.get(&ch).and_then(|l| l.iter().find(|m| m.user.id == me)).map(|m| m.since);
            ui.global::<AppState>().set_voice_elapsed(since.filter(|&s| s > 0).map(|s| elapsed(now_ms() - s)).unwrap_or_default().into());
        }
        // Terminó el aislamiento: volver a habilitar la caja de texto
        if !ui.global::<AppState>().get_can_send() && self.cur_guild().is_some_and(|g| self.timed_out_until(g) == 0) {
            self.refresh_header();
        }
    }

    // ---------- barra lateral con categorías ----------

    pub(super) fn refresh_side_items(&self) {
        let Some(g) = self.cur_guild().and_then(|g| self.guild(g)) else {
            self.adm.m_side.set_vec(Vec::new());
            return;
        };
        let empty_user = VoiceUserItem::default();
        let mut out: Vec<SideItem> = Vec::new();
        let push_channel = |out: &mut Vec<SideItem>, c: &proto::Channel, collapsed: bool| {
            let locked = c.overwrites.iter().any(|o| o.role_id == 0 && o.deny & perm::VIEW != 0)
                || (g.perms & perm::MANAGE_CHANNELS == 0 && g.everyone_perms & perm::VIEW == 0);
            match c.kind {
                ChannelKind::Text => {
                    let active = self.cur_channel == Some(c.id);
                    let u = self.unread.get(&c.id).copied().unwrap_or_default();
                    if collapsed && !active && u.mentions == 0 {
                        return;
                    }
                    out.push(SideItem {
                        kind: 1,
                        id: c.id as i32,
                        name: c.name.as_str().into(),
                        unread: u.count > 0,
                        mentions: self.badge_for(c.id),
                        muted: self.cfg.muted_channels.contains(&c.id),
                        locked,
                        active,
                        user: empty_user.clone(),
                        ..Default::default()
                    });
                }
                ChannelKind::Voice => {
                    let people = self.voice_members.get(&c.id).map(|l| l.as_slice()).unwrap_or(&[]);
                    let joined = self.my_voice == Some(c.id);
                    if collapsed && !joined && people.is_empty() {
                        return;
                    }
                    let info = if c.user_limit > 0 {
                        format!("{}/{}", people.len(), c.user_limit)
                    } else {
                        String::new()
                    };
                    out.push(SideItem {
                        kind: 2,
                        id: c.id as i32,
                        name: c.name.as_str().into(),
                        locked,
                        active: joined,
                        info: info.into(),
                        user: empty_user.clone(),
                        ..Default::default()
                    });
                    for m in people {
                        let mut u = self.voice_user(m);
                        u.name = self.display_name(Some(g.id), m.user.id, &m.user.username).into();
                        out.push(SideItem { kind: 3, id: m.user.id as i32, user: u, ..Default::default() });
                    }
                }
                ChannelKind::Dm | ChannelKind::Thread | ChannelKind::Group => {}
            }
        };
        let sorted = |parent: Option<Id>| {
            let mut v: Vec<&proto::Channel> = g
                .channels
                .iter()
                .filter(|c| match parent {
                    Some(p) => c.parent_id == Some(p),
                    // sueltos: sin categoría o con una que ya no existe
                    None => c.parent_id.is_none_or(|p| !g.categories.iter().any(|x| x.id == p)),
                })
                .collect();
            v.sort_by_key(|c| (c.kind == ChannelKind::Voice, c.position, c.id));
            v
        };
        for c in sorted(None) {
            push_channel(&mut out, c, false);
        }
        let mut cats: Vec<&proto::Category> = g.categories.iter().collect();
        cats.sort_by_key(|c| (c.position, c.id));
        for cat in cats {
            let chans = sorted(Some(cat.id));
            if chans.is_empty() && g.perms & perm::MANAGE_CHANNELS == 0 {
                continue; // categoría vacía (o sin canales que puedas ver)
            }
            let collapsed = self.cfg.collapsed.contains(&cat.id);
            out.push(SideItem {
                kind: 0,
                id: cat.id as i32,
                name: cat.name.to_uppercase().into(),
                collapsed,
                user: empty_user.clone(),
                ..Default::default()
            });
            for c in chans {
                push_channel(&mut out, c, collapsed);
            }
        }
        self.adm.m_side.set_vec(out);
    }

    pub fn category_toggle(&mut self, id: Id) {
        if let Some(i) = self.cfg.collapsed.iter().position(|&c| c == id) {
            self.cfg.collapsed.remove(i);
        } else {
            self.cfg.collapsed.push(id);
        }
        self.save_config();
        self.refresh_side_items();
    }

    /// "+" de una categoría (o -1 = sin categoría): abre el diálogo de canal nuevo.
    pub fn category_add(&mut self, id: Id) {
        self.adm.create_parent = (id >= 0).then_some(id);
        if let Some(ui) = self.ui() {
            ui.global::<AppState>().set_dialog_text("".into());
            ui.global::<AppState>().set_dialog(2);
        }
    }

    pub fn create_category(&mut self) {
        let Some(g) = self.cur_guild() else { return };
        self.ask(Prompt::NewCategory(g), "Crear categoría", "Agrupa canales (p. ej. JUEGOS, MÚSICA).", "", "Nombre de la categoría", "Crear", false);
    }

    // ---------- lista de miembros por rol ----------

    pub(super) fn refresh_member_groups(&self) {
        let Some(gid) = self.cur_guild() else { return };
        let Some(g) = self.guild(gid) else { return };
        let mut list: Vec<&Member> = self.members.get(&gid).map(|l| l.iter().collect()).unwrap_or_default();
        let name_of = |m: &Member| self.display_name(Some(gid), m.user.id, &m.user.username);
        list.sort_by_key(|m| name_of(m).to_lowercase());
        // Roles que se muestran aparte, de arriba a abajo
        let hoisted: Vec<&Role> = g.roles.iter().filter(|r| r.hoist).collect();
        let mut groups: Vec<(String, Vec<PersonItem>)> = hoisted.iter().map(|r| (r.name.to_uppercase(), Vec::new())).collect();
        let mut online = Vec::new();
        let mut offline = Vec::new();
        for m in list {
            let st = self.user_status(m.user.id);
            let p = self.member_person(gid, m, st);
            if st == Status::Offline {
                offline.push(p);
                continue;
            }
            let top_hoist = hoisted
                .iter()
                .enumerate()
                .filter(|(_, r)| m.roles.contains(&r.id))
                .max_by_key(|(_, r)| r.position)
                .map(|(i, _)| i);
            match top_hoist {
                Some(i) => groups[i].1.push(p),
                None => online.push(p),
            }
        }
        groups.push(("EN LÍNEA".into(), online));
        groups.push(("DESCONECTADOS".into(), offline));
        let items: Vec<MemberGroup> = groups
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(t, v)| MemberGroup { title: format!("{t} — {}", v.len()).into(), people: ModelRc::new(VecModel::from(v)) })
            .collect();
        self.adm.m_groups.set_vec(items);
    }

    fn member_person(&self, gid: Id, m: &Member, st: Status) -> PersonItem {
        let owner = self.guild(gid).map(|g| g.owner_id);
        let mut p = self.person(&m.user, st, i32::from(owner == Some(m.user.id)), 0, 0);
        p.name = self.display_name(Some(gid), m.user.id, &m.user.username).into();
        if let Some((img, has)) = self.guild_avatar(gid, m.user.id) {
            p.avatar = img;
            p.has_avatar = has;
        }
        if let Some(c) = self.role_color(gid, m.user.id) {
            p.name_color = c;
            p.colored = true;
        }
        if m.timeout_until > now_ms() {
            p.badge_text = "aislado".into();
        }
        p
    }

    pub(super) fn on_member_updated(&mut self, guild_id: Id, member: Member) {
        self.remember(&member.user);
        let list = self.members.entry(guild_id).or_default();
        match list.iter_mut().find(|m| m.user.id == member.user.id) {
            Some(m) => *m = member,
            None => list.push(member),
        }
        if self.cur_guild() == Some(guild_id) {
            self.refresh_member_groups();
            self.refresh_side_items();
            self.refresh_header();
            self.refresh_messages(false);
        }
        if self.adm.gs_guild == Some(guild_id) {
            self.refresh_gs_members();
            self.refresh_gs_roles();
        }
        self.refresh_ctx();
    }

}

