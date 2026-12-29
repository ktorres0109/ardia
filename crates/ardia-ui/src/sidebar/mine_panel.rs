use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ardia_state::commands::Command;
use ardia_state::downloads::{Download, DownloadState};
use ardia_state::{Action, BrowserState, ProfileId, TabId, WindowId};
use ardia_theme::layout::sidebar;
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, IntoElement, MouseButton,
    ParentElement, RenderOnce, ScrollDelta, ScrollEvent, ScrollPhase, SharedString, Styled, Subscription,
    Window, div, img, prelude::*,
};

use crate::host::{HostCommand, UiHost};
use crate::look::Palette;
use crate::msg::{Emit, Msg};
use crate::pages::history_model::{day_start, host_label, matches_query, time_label};
use crate::pages::links::{OpenMode, open_mode_for, open_url};
use crate::primitives::a11y::Accessible;
use crate::primitives::controls::tooltip;
use crate::primitives::favicon::{Favicon, favicon_of, render_favicon, resolve_favicon};
use crate::primitives::hover_fill::pressed_scale;
use crate::primitives::icons::{Icon, icon};
use crate::primitives::text_input::{InputEvent, SubmitKind, TextInput};
use crate::primitives::tokens::{Curve, Tween, duration, press_scale, type_size};
use crate::primitives::virtual_list::{self, VirtualItem, virtual_list};
use crate::scale::px;
use crate::swipe_pager::{START_DISTANCE, START_DOMINANCE};
use crate::window::chrome::Chrome;

pub const MINE_PANEL: bool = !cfg!(test);
pub const RAIL: f32 = 80.0;
pub const WIDTH: f32 = 380.0;
const RAIL_BUTTON: f32 = 56.0;
const RAIL_GAP: f32 = 4.0;
/// How far a list travels as it arrives.
const TRAVEL: f32 = 10.0;
const FIELD: f32 = 28.0;
const ROW: f32 = 44.0;
const HEADER: f32 = 30.0;
const ART: f32 = 18.0;
const RISE: f32 = 60.0;
const PULL: f32 = 160.0;
const COMMIT: f32 = 0.35;
const FLICK: f32 = 8.0;
const RECENT: usize = 300;
const ELSEWHERE: usize = 5;

const PAGE_TOOLS: &[Command] = &[
    Command::ToggleReader,
    Command::ListenToPage,
    Command::CaptureFullPage,
    Command::Capture,
    Command::CopyPageAsMarkdown,
    Command::CopyMlaCitation,
    Command::AllowCopyPaste,
    Command::ForgetSiteWhenClosed,
    Command::KeepSiteInSpace,
];

const BROWSER_TOOLS: &[Command] = &[
    Command::SearchTabs,
    Command::OpenSplitPane,
    Command::CleanUpTabs,
    Command::CloseDuplicateTabs,
    Command::ShowScreenTime,
    Command::KeyboardShortcuts,
];

fn tool_icon(command: Command) -> Icon {
    let symbol = match command {
        Command::StatsOverlay => Some("chart.bar"),
        Command::CopyMlaCitation => Some("quote.bubble.fill"),
        Command::CopyTranscript => Some("text.justify"),
        Command::OpenSplitPane => Some("rectangle.split.2x1"),
        Command::ShowScreenTime => Some("clock"),
        _ => command.spec().symbol,
    };
    symbol.and_then(Icon::from_symbol).unwrap_or(Icon::Wrench)
}

#[cfg(test)]
pub(crate) fn tools_without_an_icon() -> Vec<Command> {
    let media = [Command::VideoEnhance, Command::SoundEq, Command::StatsOverlay, Command::CopyTranscript];
    (media.iter().chain(PAGE_TOOLS).chain(BROWSER_TOOLS))
        .copied()
        .filter(|command| tool_icon(*command) == Icon::Wrench)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Spaces,
    Downloads,
    Archive,
    History,
    Routing,
    Tools,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Spaces,
        Section::Downloads,
        Section::Archive,
        Section::History,
        Section::Routing,
        Section::Tools,
    ];

    fn title(self) -> &'static str {
        match self {
            Section::Spaces => "Spaces",
            Section::Downloads => "Downloads",
            Section::Archive => "Archive",
            Section::History => "History",
            Section::Routing => "Routing",
            Section::Tools => "Tools",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::Spaces => Icon::Tabs,
            Section::Downloads => Icon::ArrowDownCircle,
            Section::Archive => Icon::Archivebox,
            Section::History => Icon::History,
            Section::Routing => Icon::SwapHorizontal,
            Section::Tools => Icon::Wrench,
        }
    }

    fn filters(self) -> &'static [&'static str] {
        match self {
            Section::Downloads => &["All", "Docs", "Images", "Media", "Other"],
            Section::History => &["All", "Today", "Closed Tabs"],
            _ => &[],
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Section::Spaces => "No open tabs",
            Section::Downloads => "Files you download appear here",
            Section::Archive => "Tabs you archive or leave unused land here",
            Section::History => "Pages you visit appear here",
            Section::Routing => "No link rules yet",
            Section::Tools => "No tools for this page",
        }
    }

    fn full_page(self) -> Option<&'static str> {
        match self {
            Section::Downloads => Some("ardia://downloads"),
            Section::History => Some("ardia://history"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Open {
    shown: bool,
    section: Section,
    filter: usize,
    cursor: usize,
    focus: bool,
    pressed: Option<InputEvent>,
    slide: Tween,
    drag: Option<f32>,
    /// Where the rail's highlight is, in sections from the top.
    rail: Tween,
    /// The list arriving after a switch, and which way it comes from.
    arrive: Tween,
    from: f32,
}

struct Search {
    input: Entity<TextInput>,
    _listening: Subscription,
}

thread_local! {
    static PANELS: RefCell<HashMap<String, Open>> = RefCell::new(HashMap::new());
}

fn with_panel<T>(window: &str, work: impl FnOnce(&mut Open) -> T) -> T {
    PANELS.with(|all| {
        work(all.borrow_mut().entry(window.to_owned()).or_insert(Open {
            shown: false,
            section: Section::Spaces,
            filter: 0,
            cursor: 0,
            focus: false,
            pressed: None,
            slide: Tween::at(0.0),
            drag: None,
            rail: Tween::at(0.0),
            arrive: Tween::at(1.0),
            from: 0.0,
        }))
    })
}

pub fn is_open(window: &str) -> bool {
    MINE_PANEL && PANELS.with(|all| all.borrow().get(window).is_some_and(|open| open.shown))
}

pub fn forget_window(window: &str) {
    PANELS.with(|all| all.borrow_mut().remove(window));
}

pub fn toggle(window: &str, section: Option<Section>) {
    with_panel(window, |open| {
        open.drag = None;
        let same = section.is_none_or(|section| section == open.section);
        if open.shown && same {
            open.shown = false;
            return;
        }
        show(open, section.unwrap_or(open.section));
    });
}

fn place(section: Section) -> f32 {
    Section::ALL.iter().position(|&one| one == section).unwrap_or(0) as f32
}

fn arrive(open: &mut Open, from: f32, now: Instant) {
    open.from = from;
    open.arrive.jump(0.0);
    open.arrive.retarget(1.0, duration::slow(), Curve::Enter, now);
}

fn show(open: &mut Open, section: Section) {
    let now = crate::sidebar::motion_clock::now();
    if open.section != section {
        open.filter = 0;
        if open.shown {
            arrive(open, (place(section) - place(open.section)).signum(), now);
        }
    }
    if open.shown {
        open.rail.retarget(place(section), duration::slow(), Curve::Move, now);
    } else {
        open.rail.jump(place(section));
        open.arrive.jump(1.0);
    }
    *open = Open {
        shown: true,
        section,
        cursor: 0,
        focus: true,
        ..*open
    };
}

fn open_width(sidebar: f32, available: f32) -> f32 {
    sidebar.max(WIDTH.min(available * 0.6))
}

/// The sidebar's width right now: it glides between the tabs' width and the panel's.
pub fn width(window: &str, sidebar: f32, available: f32, now: Instant, still: bool) -> f32 {
    let shown = PANELS.with(|all| {
        let mut all = all.borrow_mut();
        let Some(open) = all.get_mut(window) else {
            return 0.0;
        };
        let target = if open.shown { 1.0 } else { 0.0 };
        if let Some(drag) = open.drag {
            open.slide.jump(drag);
        } else if still {
            open.slide.jump(target);
        } else {
            let (time, curve) = if target > 0.0 {
                (duration::long(), Curve::Enter)
            } else {
                (duration::slow(), Curve::Move)
            };
            open.slide.retarget(target, time, curve, now);
        }
        open.slide.value(now)
    });
    sidebar + (open_width(sidebar, available) - sidebar) * shown
}

pub fn sliding(window: &str, now: Instant) -> bool {
    MINE_PANEL && PANELS.with(|all| all.borrow().get(window).is_some_and(|open| open.drag.is_some() || open.slide.running(now)))
}

/// Anything in the panel still on its way, its width included.
pub fn moving(window: &str, now: Instant) -> bool {
    MINE_PANEL
        && PANELS.with(|all| {
            all.borrow().get(window).is_some_and(|open| {
                open.slide.running(now) || open.rail.running(now) || open.arrive.running(now)
            })
        })
}

/// How much of the panel shows over the tabs, 0 to 1.
pub fn shown(window: &str) -> f32 {
    with_panel(window, |open| open.slide.value(crate::sidebar::motion_clock::now()))
}

/// How visible the tabs and the panel are: one leaves before the other comes, so their text never overlaps.
pub fn fades(shown: f32) -> (f32, f32) {
    const HANDOVER: f32 = 0.35;
    (
        (1.0 - shown / HANDOVER).clamp(0.0, 1.0),
        ((shown - HANDOVER) / (1.0 - HANDOVER)).clamp(0.0, 1.0),
    )
}

fn list_key(window: &str, section: Section, filter: usize) -> SharedString {
    SharedString::from(format!("mine-panel:{window}:{}:{filter}", section.title()))
}

#[derive(Clone, Copy, Default)]
struct Swipe {
    dx: f32,
    dy: f32,
    last: f32,
    from_open: bool,
    at_edge: bool,
    claimed: Option<bool>,
}

thread_local! {
    static SWIPES: RefCell<HashMap<String, Swipe>> = RefCell::new(HashMap::new());
}

fn claims(swipe: &Swipe) -> Option<bool> {
    let (across, along) = (swipe.dx.abs(), swipe.dy.abs());
    (across + along >= START_DISTANCE).then(|| {
        swipe.at_edge && along > across * START_DOMINANCE && (swipe.dy > 0.0) == swipe.from_open
    })
}

fn progress(swipe: &Swipe) -> f32 {
    (f32::from(swipe.from_open) - swipe.dy / PULL).clamp(0.0, 1.0)
}

fn lands_open(swipe: &Swipe) -> bool {
    if swipe.last.abs() > FLICK {
        swipe.last < 0.0
    } else if swipe.from_open {
        progress(swipe) > 1.0 - COMMIT
    } else {
        progress(swipe) > COMMIT
    }
}

fn at_edge(window: &str, profile: &ProfileId, from_open: bool) -> bool {
    let handle = if from_open {
        let (section, filter) = with_panel(window, |open| (open.section, open.filter));
        virtual_list::owned_scroll_handle(list_key(window, section, filter), window)
    } else {
        crate::sidebar::scroll_edge::handle(&format!("{window}:{profile}"))
    };
    let gone = -f32::from(handle.offset().y);
    if from_open {
        gone <= 0.5
    } else {
        gone >= f32::from(handle.max_offset().y) - 0.5
    }
}

fn release(window: &str, open_after: bool, progress: f32) {
    with_panel(window, |open| {
        open.drag = None;
        open.slide.jump(progress);
        if open_after && !open.shown {
            show(open, open.section);
        } else {
            open.shown = open_after;
        }
    });
}

fn follow_swipe(window: &str, profile: &ProfileId, event: &ScrollEvent) -> bool {
    let mut swipe = SWIPES.with(|all| all.borrow().get(window).copied()).unwrap_or_default();
    let (dx, dy) = match event.delta {
        ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
        ScrollDelta::Lines(_) => return false,
    };
    let taken = match event.gesture_phase {
        ScrollPhase::None => event.momentum_phase != ScrollPhase::None && swipe.claimed == Some(true),
        ScrollPhase::MayBegin => false,
        ScrollPhase::Began => {
            let from_open = is_open(window);
            with_panel(window, |open| open.drag = None);
            swipe = Swipe {
                dx,
                dy,
                from_open,
                at_edge: at_edge(window, profile, from_open),
                ..Swipe::default()
            };
            false
        }
        ScrollPhase::Ended | ScrollPhase::Cancelled => {
            if swipe.claimed == Some(true) && with_panel(window, |open| open.drag.is_some()) {
                let open_after = if event.gesture_phase == ScrollPhase::Cancelled {
                    swipe.from_open
                } else {
                    lands_open(&swipe)
                };
                release(window, open_after, progress(&swipe));
            }
            false
        }
        _ => {
            swipe.dx += dx;
            swipe.dy += dy;
            swipe.last = dy;
            swipe.claimed = swipe.claimed.or_else(|| claims(&swipe));
            let mine = swipe.claimed == Some(true);
            if mine {
                with_panel(window, |open| open.drag = Some(progress(&swipe)));
            }
            mine
        }
    };
    SWIPES.with(|all| all.borrow_mut().insert(window.to_owned(), swipe));
    taken
}

pub fn swipes(c: &Chrome) -> AnyElement {
    let window_key = c.window.id.as_str().to_owned();
    let profile = c.window.profile_id.clone();
    div()
        .absolute()
        .inset_0()
        .child(
            gpui::canvas(
                |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        let lets_go = matches!(event.gesture_phase, ScrollPhase::Ended | ScrollPhase::Cancelled);
                        if phase.capture()
                            && (lets_go || hitbox.should_handle_scroll(window))
                            && follow_swipe(&window_key, &profile, event)
                        {
                            cx.stop_propagation();
                            window.refresh();
                        } else if phase.capture() && lets_go {
                            window.refresh();
                        }
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

enum Art {
    Site(Favicon),
    File(String),
    Glyph(Icon),
    Space(gpui::Hsla),
}

enum Run {
    Page(String),
    Do(Act),
}

struct Tool {
    icon: Icon,
    tip: &'static str,
    run: Act,
}

struct Row {
    art: Art,
    title: String,
    detail: String,
    current: bool,
    run: Run,
    tools: Vec<Tool>,
}

enum Item {
    Header(String),
    Row(Box<Row>),
}

pub fn file_kind(name: &str) -> usize {
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext).to_ascii_lowercase();
    match ext.as_str() {
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "pages" | "ppt" | "pptx" | "key" | "xls" | "xlsx" | "csv"
        | "numbers" | "epub" => 1,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "svg" | "avif" | "tiff" => 2,
        "mp4" | "mov" | "webm" | "mkv" | "m4v" | "mp3" | "m4a" | "wav" | "flac" | "aac" | "ogg" => 3,
        _ => 4,
    }
}

fn site_label(url: &str) -> String {
    if url.starts_with("file:") {
        "File on this Mac".into()
    } else {
        host_label(url)
    }
}

#[derive(IntoElement)]
struct Panel {
    state: Arc<BrowserState>,
    window: WindowId,
    profile: ProfileId,
    tab: TabId,
    host: Arc<dyn UiHost>,
    emit: Emit,
    p: Palette,
    header: f32,
    wide: f32,
    shown: f32,
}

pub fn panel(c: &Chrome) -> Option<AnyElement> {
    let key = c.window.id.as_str();
    if !is_open(key) && !sliding(key, crate::sidebar::motion_clock::now()) {
        return None;
    }
    let ink = c.ink();
    Some(
        Panel {
            state: c.state.clone(),
            window: c.window.id.clone(),
            profile: c.window.profile_id.clone(),
            tab: c.active.map_or_else(|| TabId::from(""), |tab| tab.id.clone()),
            host: Arc::clone(c.host),
            emit: c.emit.clone(),
            p: *ink.p,
            header: c.layout.header,
            wide: open_width(c.layout.sidebar_width, c.layout.width),
            shown: shown(key),
        }
        .into_any_element(),
    )
}

impl Panel {
    fn msg(&self, msg: Msg) -> Act {
        let emit = self.emit.clone();
        Rc::new(move |window, cx| {
            emit.send(msg.clone(), window, cx);
            window.refresh();
        })
    }

    fn act(&self, work: impl Fn(&Arc<dyn UiHost>) + 'static) -> Act {
        let host = Arc::clone(&self.host);
        Rc::new(move |window, _| {
            work(&host);
            window.refresh();
        })
    }

    fn site(&self, url: &str, favicon: Option<&str>) -> Art {
        Art::Site(match self.host.page_favicon(&self.profile, url) {
            Some(image) => Favicon::Image(image),
            None => resolve_favicon(
                favicon_of(url, favicon, None, &host_label(url)),
                self.host.as_ref(),
                &self.profile,
            ),
        })
    }

    fn space_name(&self, id: &str) -> String {
        self.state.profile(id).map_or_else(|| "a deleted space".into(), |p| p.name.clone())
    }

    fn file_row(&self, download: &Download) -> Row {
        let active = download.state == DownloadState::Downloading;
        let path = download.path.clone();
        let reveal = path.clone();
        let id = download.id.to_string();
        let mut tools = Vec::new();
        if !active && download.state == DownloadState::Finished {
            tools.push(Tool {
                icon: Icon::Folder,
                tip: "Show in Finder",
                run: self.act(move |host| host.send(HostCommand::RevealPath(reveal.clone()))),
            });
        }
        if !active {
            tools.push(Tool {
                icon: Icon::XMark,
                tip: "Remove from List",
                run: self.msg(Msg::Store(Action::RemoveDownload { id })),
            });
        }
        let status = crate::pages::downloads::download_status(download, true);
        let finished = download.state == DownloadState::Finished;
        Row {
            art: Art::File(if path.is_empty() { download.filename.clone() } else { path.clone() }),
            title: if download.filename.is_empty() { "Preparing…".into() } else { download.filename.clone() },
            detail: format!("{status} · {}", host_label(&download.url)),
            current: active,
            run: Run::Do(self.act(move |host| {
                if finished {
                    host.send(HostCommand::OpenDownload(path.clone()));
                }
            })),
            tools,
        }
    }

    fn tab_row(&self, tab: &ardia_state::tabs::Tab) -> Row {
        let (id, mute) = (tab.id.clone(), tab.id.clone());
        let muted = tab.muted;
        let mut tools = Vec::new();
        if tab.live.audible || muted {
            tools.push(Tool {
                icon: if muted { Icon::SpeakerSlash } else { Icon::Speaker },
                tip: if muted { "Unmute" } else { "Mute" },
                run: self.msg(Msg::Mute { tab: mute, muted: !muted }),
            });
        }
        tools.push(Tool {
            icon: Icon::XMark,
            tip: "Close Tab",
            run: self.msg(Msg::CloseTab(tab.id.clone())),
        });
        Row {
            art: self.site(&tab.url, tab.favicon.as_deref()),
            title: tab.display_title().to_string(),
            detail: site_label(&tab.url),
            current: id == self.tab,
            run: Run::Do(self.msg(Msg::SwitchToTab(id))),
            tools,
        }
    }

    fn spaces(&self, query: &str) -> Vec<Item> {
        let tabs = |id: &ProfileId| {
            self.state
                .tabs
                .values()
                .filter(|tab| tab.profile_id == *id && tab.pin.is_none())
                .filter(|tab| {
                    !ardia_state::tabs::is_new_tab_url(&tab.url)
                        && !ardia_state::new_tab_extensions::is_extension_new_tab(&tab.url)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut out = vec![Item::Header("Spaces".into())];
        for id in self.state.profile_order.iter() {
            let Some(space) = self.state.profile(id.as_str()) else { continue };
            if !matches_query(query, &[&space.name]) {
                continue;
            }
            let hidden = self.state.mine_space_hidden(id);
            let open = tabs(id).len();
            out.push(Item::Row(Box::new(Row {
                art: Art::Space(crate::primitives::theme_bridge::hsla(ardia_theme::profile_accent(space.look()))),
                title: space.name.clone(),
                detail: format!(
                    "{open} open {}{}",
                    if open == 1 { "tab" } else { "tabs" },
                    if hidden { " · skipped when swiping" } else { "" }
                ),
                current: *id == self.profile,
                run: Run::Do(self.msg(Msg::Store(Action::SwitchProfile {
                    window: self.window.clone(),
                    profile: id.clone(),
                }))),
                tools: vec![Tool {
                    icon: if hidden { Icon::EyeSlash } else { Icon::Eye },
                    tip: if hidden { "Show When Swiping" } else { "Hide When Swiping" },
                    run: self.msg(crate::profiles::menu::mine_flip_hidden(&self.state, id)),
                }],
            })));
        }
        if out.len() == 1 {
            out.clear();
        }
        for id in self.state.mine_swipe_order(&self.profile).iter() {
            let shown: Vec<Item> = tabs(id)
                .iter()
                .filter(|tab| matches_query(query, &[&tab.display_title(), &tab.url]))
                .map(|tab| Item::Row(Box::new(self.tab_row(tab))))
                .collect();
            if !shown.is_empty() {
                out.push(Item::Header(format!("Open in {}", self.space_name(id.as_str()))));
                out.extend(shown);
            }
        }
        out
    }

    fn downloads(&self, query: &str, filter: usize) -> Vec<Item> {
        let all = crate::pages::downloads::shown_downloads(&self.state, &self.window).items;
        let (here, gone): (Vec<_>, Vec<_>) = all
            .iter()
            .filter(|d| matches_query(query, &[&d.filename, &d.url]))
            .filter(|d| filter == 0 || filter == file_kind(&d.filename))
            .partition(|d| crate::pages::downloads::file_exists(d));
        let mut out: Vec<Item> = here.iter().map(|d| Item::Row(Box::new(self.file_row(d)))).collect();
        if !gone.is_empty() {
            let ids: Vec<String> = gone.iter().map(|d| d.id.to_string()).collect();
            let clear = self.msg(Msg::Stores(
                ids.into_iter().map(|id| Action::RemoveDownload { id }).collect(),
            ));
            let many = gone.len();
            out.push(Item::Header("Moved or Deleted".into()));
            out.push(Item::Row(Box::new(Row {
                art: Art::Glyph(Icon::Trash),
                title: format!("Clear {many} missing {}", if many == 1 { "file" } else { "files" }),
                detail: "Only takes them off this list".into(),
                current: false,
                run: Run::Do(clear),
                tools: Vec::new(),
            })));
        }
        out
    }

    fn tool_state(&self, command: Command) -> String {
        let on = match command {
            Command::ForgetSiteWhenClosed => self.host.forgets_site(&self.tab),
            Command::AllowCopyPaste => self.host.unlocks_site(&self.tab),
            Command::KeepSiteInSpace => match self.host.site_home(&self.tab) {
                Some(space) => return format!("On · opens in {space}"),
                None => false,
            },
            _ => false,
        };
        if on { "On".to_owned() } else { String::new() }
    }

    fn tools(&self, query: &str) -> Vec<Item> {
        let url = self
            .state
            .tab(self.tab.as_str())
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        let mut groups: Vec<(&str, Vec<Command>)> = Vec::new();
        if crate::site::model::site_origin(&url).is_some() {
            let mut media = vec![Command::VideoEnhance, Command::SoundEq, Command::StatsOverlay];
            if crate::site::controls::is_youtube_video(&url) {
                media.push(Command::CopyTranscript);
            }
            groups.push(("Video and Sound", media));
            groups.push(("This Page", PAGE_TOOLS.to_vec()));
        }
        groups.push(("Browser", BROWSER_TOOLS.to_vec()));
        let mut out = Vec::new();
        for (header, commands) in groups {
            let rows: Vec<Item> = commands
                .into_iter()
                .filter_map(|command| {
                    let spec = command.spec();
                    let title = match command {
                        Command::VideoEnhance => "Sharper Video".to_owned(),
                        Command::SoundEq => "Sound".to_owned(),
                        Command::StatsOverlay => "Video Stats".to_owned(),
                        Command::ToggleReader => "Reading Mode".to_owned(),
                        Command::ListenToPage => "Listen".to_owned(),
                        _ => spec.command_bar_title(None),
                    };
                    matches_query(query, &[&title]).then(|| {
                        let send = self.msg(Msg::command(command.id()));
                        let window = self.window.as_str().to_owned();
                        let run: Act = Rc::new(move |at, cx| {
                            with_panel(&window, |open| open.shown = false);
                            send(at, cx);
                        });
                        Item::Row(Box::new(Row {
                            art: Art::Glyph(
                                tool_icon(command),
                            ),
                            title,
                            detail: self.tool_state(command),
                            current: false,
                            run: Run::Do(run),
                            tools: Vec::new(),
                        }))
                    })
                })
                .collect();
            if !rows.is_empty() {
                out.push(Item::Header(header.into()));
                out.extend(rows);
            }
        }
        out
    }

    fn grouped<T>(&self, list: &[T], at: impl Fn(&T) -> i64, row: impl Fn(&T) -> Row) -> Vec<Item> {
        let today = day_start(ardia_state::store::now_ms());
        let mut out = Vec::new();
        let mut last = "";
        for entry in list {
            let label = crate::pages::library::day_label(at(entry), today);
            if label != last {
                out.push(Item::Header(label.into()));
                last = label;
            }
            out.push(Item::Row(Box::new(row(entry))));
        }
        out
    }

    fn reopens(&self, entry: &ardia_state::closed::ClosedTab, said: String) -> Row {
        let (url, title) = (&entry.tab.url, &entry.tab.title);
        Row {
            art: self.site(url, entry.tab.favicon.as_deref()),
            title: if title.is_empty() { url.clone() } else { title.clone() },
            detail: format!("{said} · {}", site_label(url)),
            current: false,
            run: Run::Do(self.msg(Msg::Store(Action::RestoreClosed {
                id: entry.id.clone(),
                window: Some(self.window.clone()),
            }))),
            tools: Vec::new(),
        }
    }

    /// Tabs put away after sitting unused, and pages archived by hand; closed tabs belong to History.
    fn archive(&self, query: &str) -> Vec<Item> {
        let mut found: Vec<(i64, Row)> = self
            .state
            .closed
            .cleaned_tabs
            .iter()
            .filter(|entry| entry.tab.profile_id == self.profile)
            .filter(|entry| {
                let url = &entry.tab.url;
                !url.is_empty()
                    && !ardia_state::tabs::is_new_tab_url(url)
                    && !ardia_state::new_tab_extensions::is_extension_new_tab(url)
            })
            .filter(|entry| matches_query(query, &[&entry.tab.title, &entry.tab.url]))
            .map(|entry| (entry.closed_at, self.reopens(entry, "Auto-archived".to_owned())))
            .collect();
        let saved = crate::pages::library::shown(
            &self.host.library_items(),
            crate::pages::library::Filter::All,
            query,
        );
        let here = |item: &&crate::pages::library::LibraryItem| {
            item.space.is_empty() || item.space == self.profile.as_str()
        };
        found.extend(saved.iter().filter(here).map(|item| {
            let remove = item.url.clone();
            let row = Row {
                art: self.site(&item.url, None),
                title: if item.title.trim().is_empty() { item.url.clone() } else { item.title.clone() },
                detail: format!("Archived by you · {}", site_label(&item.url)),
                current: false,
                run: Run::Page(item.url.clone()),
                tools: vec![Tool {
                    icon: Icon::XMark,
                    tip: "Remove from Archive",
                    run: self.act(move |host| host.library_remove(remove.clone())),
                }],
            };
            (item.saved_ms, row)
        }));
        found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let today = day_start(ardia_state::store::now_ms());
        let mut out = Vec::new();
        let archivable = self.state.tab(self.tab.as_str()).is_some_and(|tab| {
            !tab.profile_id.is_incognito() && (tab.url.starts_with("https://") || tab.url.starts_with("http://"))
        });
        if query.is_empty() && archivable {
            out.push(Item::Row(Box::new(Row {
                art: Art::Glyph(Icon::Plus),
                title: "Archive This Tab".into(),
                detail: "Keeps it here for later · ⌃⌘S".into(),
                current: false,
                run: Run::Do(self.msg(Msg::command("saveForLater"))),
                tools: Vec::new(),
            })));
        }
        let mut last = "";
        for (at, row) in found {
            let label = crate::pages::library::day_label(at, today);
            if label != last {
                out.push(Item::Header(label.into()));
                last = label;
            }
            out.push(Item::Row(Box::new(row)));
        }
        out
    }

    fn closed(&self, query: &str) -> Vec<Item> {
        self.state
            .closed
            .tabs
            .iter()
            .rev()
            .filter(|closed| closed.tab.profile_id == self.profile && !closed.tab.url.is_empty())
            .filter(|closed| matches_query(query, &[&closed.tab.title, &closed.tab.url]))
            .map(|closed| {
                let said = format!("Closed {}", time_label(closed.closed_at));
                Item::Row(Box::new(self.reopens(closed, said)))
            })
            .collect()
    }

    fn history(&self, query: &str, filter: usize) -> Vec<Item> {
        if filter == 2 {
            return self.closed(query);
        }
        let Some(history) = self.state.history_of(&self.profile) else {
            return Vec::new();
        };
        let today = day_start(ardia_state::store::now_ms());
        let mut entries: Vec<_> = if query.contains(char::is_whitespace) {
            let mut found: Vec<_> =
                history.entries().filter(|e| matches_query(query, &[&e.title, &e.url])).collect();
            found.sort_by_key(|e| std::cmp::Reverse(e.last_visit));
            found.truncate(RECENT);
            found
        } else {
            history.search(query, RECENT)
        };
        if filter == 1 {
            entries.retain(|entry| entry.last_visit >= today);
        }
        self.grouped(
            &entries,
            |entry| entry.last_visit,
            |entry| Row {
                art: self.site(&entry.url, entry.favicon.as_deref()),
                title: if entry.title.is_empty() { entry.url.clone() } else { entry.title.clone() },
                detail: format!("{} · {}", time_label(entry.last_visit), site_label(&entry.url)),
                current: false,
                run: Run::Page(entry.url.clone()),
                tools: vec![Tool {
                    icon: Icon::XMark,
                    tip: "Remove from History",
                    run: self.msg(Msg::Store(Action::RemoveHistoryPages {
                        profile: self.profile.clone(),
                        urls: vec![entry.url.clone()],
                    })),
                }],
            },
        )
    }

    fn opens_in(&self, target: &ardia_state::air_traffic::Target) -> String {
        use ardia_state::air_traffic::OpenAs;
        let space = match &target.profile_id {
            Some(id) => self.space_name(id.as_str()),
            None => "the space you used last".into(),
        };
        match target.open {
            OpenAs::Tab => format!("Opens in {space}"),
            OpenAs::Window => format!("Opens in {space}, new window"),
            OpenAs::LittleArdia => format!("Opens in {space}, small window"),
        }
    }

    fn routing(&self, query: &str) -> Vec<Item> {
        use ardia_state::air_traffic::LinkCondition;
        let settings = || {
            crate::settings::SettingsDestination::from_section("automations", None)
                .map_or(Msg::Command("openSettings".into()), Msg::SettingsTo)
        };
        let config = &self.state.air_traffic;
        let mut rules = Vec::new();
        for (index, rule) in config.rules.iter().enumerate() {
            let what = match &rule.when {
                LinkCondition::Any => "Every link".to_owned(),
                LinkCondition::Site(site) => site.clone(),
                LinkCondition::Pattern(text) => text.clone(),
                LinkCondition::Contains(text) => format!("Contains {text}"),
                LinkCondition::Equals(text) => format!("Exactly {text}"),
            };
            let title = match &rule.from {
                Some(app) => format!("{what}, from {}", app.name),
                None => what,
            };
            let detail = self.opens_in(&rule.target);
            if !matches_query(query, &[&title, &detail]) {
                continue;
            }
            let (mut flipped, mut without) = ((**config).clone(), (**config).clone());
            flipped.rules[index].enabled = !rule.enabled;
            without.rules.remove(index);
            rules.push(Item::Row(Box::new(Row {
                art: Art::Glyph(Icon::Link),
                title,
                detail: if rule.enabled { detail } else { format!("Off · {detail}") },
                current: false,
                run: Run::Do(self.msg(settings())),
                tools: vec![
                    Tool {
                        icon: if rule.enabled { Icon::Pause } else { Icon::Play },
                        tip: if rule.enabled { "Turn Off" } else { "Turn On" },
                        run: self.msg(Msg::Store(Action::SetAirTraffic { config: flipped })),
                    },
                    Tool {
                        icon: Icon::XMark,
                        tip: "Delete Rule",
                        run: self.msg(Msg::Store(Action::SetAirTraffic { config: without })),
                    },
                ],
            })));
        }
        let mut out = Vec::new();
        if !rules.is_empty() {
            out.push(Item::Header("Links from Other Apps".into()));
            out.extend(rules);
        }
        let homes: Vec<Item> = self
            .host
            .site_homes()
            .into_iter()
            .filter(|(site, space)| matches_query(query, &[site, space]))
            .map(|(site, space)| {
                let address = format!("https://{site}");
                Item::Row(Box::new(Row {
                    art: self.site(&address, None),
                    title: site,
                    detail: format!("Always opens in {space}"),
                    current: false,
                    run: Run::Page(address),
                    tools: Vec::new(),
                }))
            })
            .collect();
        if !homes.is_empty() {
            out.push(Item::Header("Sites That Stay in One Space".into()));
            out.extend(homes);
        }
        if query.is_empty() {
            out.push(Item::Header("Everything Else".into()));
            out.push(Item::Row(Box::new(Row {
                art: Art::Glyph(Icon::Globe),
                title: "Links no rule catches".into(),
                detail: config
                    .fallback
                    .as_ref()
                    .map_or_else(|| "Open where you are".into(), |target| self.opens_in(target)),
                current: false,
                run: Run::Do(self.msg(settings())),
                tools: Vec::new(),
            })));
            out.push(Item::Row(Box::new(Row {
                art: Art::Glyph(Icon::Plus),
                title: "New Rule".into(),
                detail: "Opens Settings, Automations".into(),
                current: false,
                run: Run::Do(self.msg(settings())),
                tools: Vec::new(),
            })));
        }
        out
    }

    fn list(&self, section: Section, query: &str, filter: usize) -> Vec<Item> {
        match section {
            Section::Spaces => self.spaces(query),
            Section::Downloads => self.downloads(query, filter),
            Section::Archive => self.archive(query),
            Section::History => self.history(query, filter),
            Section::Routing => self.routing(query),
            Section::Tools => self.tools(query),
        }
    }

    fn items(&self, open: Open, query: &str) -> Vec<Item> {
        let mut out = self.list(open.section, query, open.filter);
        if query.is_empty() {
            return out;
        }
        for section in Section::ALL {
            if section == open.section {
                continue;
            }
            let rows = self
                .list(section, query, 0)
                .into_iter()
                .filter(|item| matches!(item, Item::Row(_)))
                .take(ELSEWHERE);
            let before = out.len();
            out.push(Item::Header(format!("In {}", section.title())));
            out.extend(rows);
            if out.len() == before + 1 {
                out.pop();
            }
        }
        out
    }

    fn runner(&self, run: &Run) -> Rc<dyn Fn(OpenMode, &mut Window, &mut App)> {
        match run {
            Run::Do(act) => {
                let act = Rc::clone(act);
                Rc::new(move |_, window, cx| act(window, cx))
            }
            Run::Page(url) => {
                let (host, at, tab, url) =
                    (Arc::clone(&self.host), self.window.clone(), self.tab.clone(), url.clone());
                Rc::new(move |mode, _, _| {
                    host.library_mark_read(url.clone());
                    open_url(&host, &at, &tab, &url, mode);
                })
            }
        }
    }

    fn rail(&self, current: Section, at: f32) -> AnyElement {
        let p = self.p;
        let key = self.window.as_str().to_owned();
        let close = key.clone();
        div()
            .flex_none()
            .w(px(RAIL))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .child(crate::sidebar::header::window_drag(
                div().flex_none().w_full().h(px(self.header.max(38.0))),
            ))
            .child(div().flex_1().min_h_0().flex().flex_col().justify_center().child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(RAIL_GAP))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(at * (RAIL_BUTTON + RAIL_GAP)))
                            .w(px(68.))
                            .h(px(RAIL_BUTTON))
                            .rounded(px(10.))
                            .bg(p.tab_selected),
                    )
                    .children(Section::ALL.iter().map(|&section| {
                        let on = section == current;
                        let key = key.clone();
                        div()
                            .id(SharedString::from(format!("mine-rail-{}", section.title())))
                            .debug_selector(move || format!("mine-rail-{}", section.title()))
                            .a11y_button(section.title())
                            .w(px(68.))
                            .h(px(RAIL_BUTTON))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(5.))
                            .rounded(px(10.))
                            .when(!on, |this| this.hover(move |style| style.bg(p.tab_hover)))
                            .active(|style| pressed_scale(style, press_scale::ICON))
                            .child(icon(section.icon(), 19., if on { p.accent } else { p.text }))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if on { p.text } else { p.text_secondary })
                                    .child(section.title()),
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, _| {
                                with_panel(&key, |open| show(open, section));
                                window.refresh();
                            })
                    })),
            ))
            .child(
                div()
                    .id("mine-panel-back")
                    .debug_selector(|| "mine-panel-back".into())
                    .a11y_button("Back to Tabs")
                    .flex_none()
                    .mb(px(10.))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .hover(move |style| style.bg(p.tab_hover))
                    .tooltip(tooltip("Back to Tabs (Esc)".into(), &p))
                    .child(icon(Icon::ChevronLeft, 14., p.text_secondary))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, _| {
                        with_panel(&close, |open| open.shown = false);
                        window.refresh();
                    }),
            )
            .into_any_element()
    }

    fn row(&self, row: &Row, at: usize, lit: bool) -> AnyElement {
        let p = self.p;
        let run = self.runner(&row.run);
        let middle = Rc::clone(&run);
        let group = SharedString::from(format!("mine-row-{at}"));
        let art = match &row.art {
            Art::Site(favicon) => render_favicon(favicon, ART, &p),
            Art::File(path) => match self.host.file_icon(path, ART) {
                Some(image) => img(image).size(px(ART)).into_any_element(),
                None => icon(Icon::Doc, 16., p.icon).into_any_element(),
            },
            Art::Glyph(glyph) => icon(*glyph, 15., p.icon).into_any_element(),
            Art::Space(color) => div().size(px(11.)).rounded_full().bg(*color).into_any_element(),
        };
        div()
            .id(("mine-row", at))
            .debug_selector(move || format!("mine-row-{at}"))
            .a11y_button(SharedString::from(row.title.clone()))
            .group(group.clone())
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(lit, |this| this.bg(p.tab_selected))
            .when(!lit, |this| this.hover(move |style| style.bg(p.tab_hover)))
            .active(|style| pressed_scale(style, press_scale::CONTROL))
            .on_click(move |event, window, cx| {
                let keys = event.modifiers();
                let held = crate::keybindings::primary_held(&keys);
                let mode = match open_mode_for(held, keys.shift, keys.alt, false) {
                    OpenMode::Current => OpenMode::Foreground,
                    mode => mode,
                };
                run(mode, window, cx);
            })
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                cx.stop_propagation();
                middle(OpenMode::Background, window, cx);
            })
            .child(div().flex_none().size(px(ART)).flex().items_center().justify_center().child(art))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(type_size::body()))
                            .font_weight(if row.current { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(p.text)
                            .child(SharedString::from(row.title.clone())),
                    )
                    .when(!row.detail.is_empty(), |this| {
                        this.child(
                            div()
                                .truncate()
                                .text_size(px(type_size::small()))
                                .text_color(p.text_secondary)
                                .child(SharedString::from(row.detail.clone())),
                        )
                    }),
            )
            .children(row.tools.iter().enumerate().map(|(n, tool)| {
                let run = Rc::clone(&tool.run);
                div()
                    .id(("mine-tool", at * 8 + n))
                    .debug_selector(move || format!("mine-tool-{at}-{n}"))
                    .a11y_button(tool.tip)
                    .flex_none()
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .when(!lit, |this| this.opacity(0.).group_hover(group.clone(), |style| style.opacity(1.)))
                    .hover(move |style| style.bg(p.toolbar_pressed))
                    .tooltip(tooltip(tool.tip.into(), &p))
                    .child(icon(tool.icon, 12., p.text_secondary))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        run(window, cx);
                    })
            }))
            .into_any_element()
    }

    fn chips(&self, open: Open) -> Option<AnyElement> {
        let p = self.p;
        let filters = open.section.filters();
        (!filters.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .pb(px(6.))
                .children(filters.iter().enumerate().map(|(at, title)| {
                    let on = at == open.filter;
                    let key = self.window.as_str().to_owned();
                    div()
                        .id(("mine-filter", at))
                        .debug_selector(move || format!("mine-filter-{at}"))
                        .a11y_button(*title)
                        .h(px(22.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .text_size(px(type_size::small()))
                        .text_color(if on { p.text } else { p.text_secondary })
                        .when(on, |this| this.bg(p.tab_selected))
                        .when(!on, |this| this.hover(move |style| style.bg(p.tab_hover)))
                        .child(*title)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, _| {
                            with_panel(&key, |open| {
                                if open.filter != at {
                                    arrive(open, 0.0, crate::sidebar::motion_clock::now());
                                }
                                open.filter = at;
                                open.cursor = 0;
                            });
                            window.refresh();
                        })
                }))
                .into_any_element()
        })
    }
}

impl RenderOnce for Panel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let key = self.window.as_str().to_owned();
        let search = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("mine-panel:{key}"))),
            cx,
            |window, cx| {
                let input = crate::pages::shell_search(
                    format!("mine-panel-search:{key}"),
                    "Search everything",
                    &p,
                    window,
                    cx,
                );
                let key = key.clone();
                let listening = cx.subscribe(&input, move |_, _, event: &InputEvent, cx| {
                    with_panel(&key, |open| open.pressed = Some(*event));
                    cx.notify();
                });
                Search { input, _listening: listening }
            },
        );
        let search = search.read(cx).input.clone();
        let pressed = with_panel(&key, |open| open.pressed.take());
        match pressed {
            Some(InputEvent::Changed { .. }) => with_panel(&key, |open| open.cursor = 0),
            Some(InputEvent::Down) => with_panel(&key, |open| open.cursor += 1),
            Some(InputEvent::Up) => with_panel(&key, |open| open.cursor = open.cursor.saturating_sub(1)),
            Some(InputEvent::Cancel) if search.read(cx).text().is_empty() => {
                with_panel(&key, |open| open.shown = false);
                window.defer(cx, |window, _| window.refresh());
            }
            Some(InputEvent::Cancel) => {
                with_panel(&key, |open| open.cursor = 0);
                search.update(cx, |input, cx| input.set_text("", false, cx));
            }
            _ => {}
        }
        let open = with_panel(&key, |open| {
            let now = *open;
            open.focus = false;
            now
        });
        if open.focus {
            search.update(cx, |input, cx| input.select_all_text(cx));
            crate::primitives::text_input::focus_input(&search, window, cx);
        }
        let query = search.read(cx).text().trim().to_owned();
        let items = self.items(open, &query);
        let picks: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item, Item::Row(_)))
            .map(|(at, _)| at)
            .collect();
        let cursor = picks.get(open.cursor.min(picks.len().saturating_sub(1))).copied();
        // Return runs only a row that is lit; an empty search lights none.
        let lit = cursor.filter(|_| open.cursor > 0 || !query.is_empty());
        let chosen = lit.and_then(|at| match &items[at] {
            Item::Row(row) => Some(self.runner(&row.run)),
            Item::Header(_) => None,
        });
        with_panel(&key, |open| open.cursor = open.cursor.min(picks.len().saturating_sub(1)));
        if let (Some(InputEvent::Submit(kind)), Some(run)) = (pressed, chosen) {
            let mode = match kind {
                SubmitKind::Alternate => OpenMode::Background,
                _ => OpenMode::Foreground,
            };
            window.defer(cx, move |window, cx| run(mode, window, cx));
        }
        let list_key = list_key(&key, open.section, open.filter);
        let handle = virtual_list::owned_scroll_handle(list_key.clone(), &key);
        let body = if items.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px(px(20.))
                .text_size(px(type_size::body()))
                .text_color(p.text_tertiary)
                .child(if query.is_empty() { open.section.empty() } else { "Nothing matches" })
                .into_any_element()
        } else {
            let rows = virtual_list(list_key, &handle)
                .items_with(virtual_list::next_revision(), items.len(), |at| match &items[at] {
                    Item::Header(_) => VirtualItem::header(SharedString::from(format!("h{at}")), HEADER),
                    Item::Row(_) => VirtualItem::new(SharedString::from(format!("r{at}")), ROW),
                })
                .keep(lit.map(|at| SharedString::from(format!("r{at}"))))
                .render(|at, _| match &items[at] {
                    Item::Header(title) => div()
                        .h(px(HEADER))
                        .px(px(8.))
                        .pb(px(5.))
                        .flex()
                        .items_end()
                        .text_size(px(type_size::small()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_secondary)
                        .child(SharedString::from(title.clone()))
                        .into_any_element(),
                    Item::Row(row) => self.row(row, at, lit == Some(at)),
                });
            div()
                .id("mine-panel-list")
                .debug_selector(|| "mine-panel-list".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(div().w_full().pb(px(16.)).child(rows))
                .into_any_element()
        };
        let full = open.section.full_page().map(|url| {
            let (host, at, tab) = (Arc::clone(&self.host), self.window.clone(), self.tab.clone());
            div()
                .id("mine-panel-full")
                .debug_selector(|| "mine-panel-full".into())
                .a11y_button("Open as Page")
                .flex_none()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .hover(move |style| style.bg(p.tab_hover))
                .tooltip(tooltip("Open as Page".into(), &p))
                .child(icon(Icon::Expand, 13., p.text_secondary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, _| open_url(&host, &at, &tab, url, OpenMode::Foreground))
        });
        let now = crate::sidebar::motion_clock::now();
        let arrived = open.arrive.value(now);
        div()
            .id("mine-panel")
            .debug_selector(|| "mine-panel".into())
            .h_full()
            .w(px(self.wide))
            .relative()
            .top(px((1.0 - self.shown) * RISE))
            .opacity(fades(self.shown).1)
            .flex()
            .text_color(p.text)
            .child(self.rail(open.section, open.rail.value(now)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .pr(px(sidebar::INSET))
                    .pt(px(ardia_theme::layout::lights::ARC_CENTER[1] - FIELD / 2.0))
                    .child(
                        div()
                            .flex_none()
                            .pl(px(10.))
                            .pb(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .id("mine-panel-field")
                                    .debug_selector(|| "mine-panel-field".into())
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(FIELD))
                                    .px(px(10.))
                                    .rounded(px(9.))
                                    .bg(p.pinned_resting)
                                    .border(px(0.5))
                                    .border_color(p.pinned_resting_stroke)
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(icon(Icon::Search, 13., p.text_secondary))
                                    .child(div().flex_1().min_w_0().child(search)),
                            )
                            .children(full),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .relative()
                            .top(px(open.from * TRAVEL * (1.0 - arrived)))
                            .opacity(arrived)
                            .children(self.chips(open))
                            .child(body),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_the_panel_toggles_and_remembers_its_section() {
        let state = |window: &str| with_panel(window, |open| (open.shown, open.section));
        toggle("w", Some(Section::History));
        assert_eq!(state("w"), (true, Section::History));
        with_panel("w", |open| open.filter = 2);
        toggle("w", Some(Section::Archive));
        assert_eq!(state("w"), (true, Section::Archive), "another section switches, it does not close");
        assert_eq!(with_panel("w", |open| open.filter), 0);
        toggle("w", Some(Section::Archive));
        assert_eq!(state("w"), (false, Section::Archive));
        toggle("w", None);
        assert_eq!(state("w"), (true, Section::Archive));
        forget_window("w");
        assert_eq!(state("w"), (false, Section::Spaces));
    }

    #[test]
    fn mine_the_sidebar_glides_to_the_panel_and_back() {
        use std::time::Duration;
        let start = Instant::now();
        let at = |ms: u64| width("glide", 200., 1400., start + Duration::from_millis(ms), false);
        assert_eq!(at(0), 200.);
        with_panel("glide", |open| open.shown = true);
        assert_eq!(at(0), 200.);
        let middle = at(60);
        assert!(middle > 200. && middle < WIDTH, "{middle}");
        assert_eq!(at(5000), WIDTH);
        with_panel("glide", |open| open.shown = false);
        assert_eq!(at(5000), WIDTH);
        assert_eq!(at(9000), 200.);
        assert_eq!(width("never opened", 200., 1400., start, false), 200.);
        forget_window("glide");
    }

    #[test]
    fn mine_tabs_and_panel_never_show_through_each_other() {
        assert_eq!((fades(0.0), fades(1.0)), ((1.0, 0.0), (0.0, 1.0)));
        for step in 0..=100 {
            let (tabs, panel) = fades(step as f32 / 100.0);
            assert!(tabs == 0.0 || panel == 0.0, "{step}");
        }
    }

    #[test]
    fn mine_the_rail_highlight_travels_and_the_list_arrives_from_its_side() {
        toggle("rail", Some(Section::Spaces));
        assert!(!with_panel("rail", |open| open.rail.started.is_some()), "opening does not travel");
        toggle("rail", Some(Section::Archive));
        let open = with_panel("rail", |open| *open);
        assert_eq!((open.rail.from, open.rail.to, open.from), (0.0, 2.0, 1.0));
        assert_eq!((open.arrive.from, open.arrive.to), (0.0, 1.0));
        toggle("rail", Some(Section::Downloads));
        assert_eq!(with_panel("rail", |open| open.from), -1.0);
        forget_window("rail");
    }

    #[test]
    fn mine_only_a_vertical_swipe_from_the_end_of_a_list_moves_the_library() {
        let up = Swipe { dy: -40.0, at_edge: true, ..Swipe::default() };
        assert_eq!(claims(&up), Some(true));
        assert_eq!(claims(&Swipe { at_edge: false, ..up }), Some(false), "a list mid scroll keeps it");
        assert_eq!(claims(&Swipe { dx: 40.0, ..up }), Some(false), "sideways switches spaces");
        assert_eq!(claims(&Swipe { from_open: true, ..up }), Some(false), "open only closes downward");
        assert_eq!(claims(&Swipe { dy: -1.0, ..up }), None);
        assert!(!lands_open(&up), "a short slow pull settles back");
        assert!(lands_open(&Swipe { dy: -80.0, ..up }));
        assert!(lands_open(&Swipe { last: -12.0, ..up }), "a flick opens");
        let down = Swipe { dy: 80.0, from_open: true, ..up };
        assert!(!lands_open(&down));
    }

    #[test]
    fn mine_files_sort_into_the_filter_with_the_same_number() {
        let filters = Section::Downloads.filters();
        for (name, kind) in [("a.PDF", "Docs"), ("b.jpeg", "Images"), ("c.mov", "Media"), ("d", "Other")] {
            assert_eq!(filters[file_kind(name)], kind, "{name}");
        }
    }
}
