use std::rc::Rc;

use ardia_state::TabId;
use ardia_state::omnibox::url::display_host;
use ardia_state::tabs::Tab;
use ardia_theme::layout::panel;
use ardia_theme::tokens::{radius, space};
use gpui::{AnyElement, Hsla, IntoElement, ParentElement, Styled, div, prelude::*};

use crate::msg::{FindMsg, MenuTarget, Msg};
use crate::primitives::controls::{ButtonKind, IconButton, PushButton};
use crate::primitives::favicon::render_favicon;
use crate::primitives::icons::Icon;
use crate::primitives::tokens::type_size;
use crate::scale::px;
use crate::settings::SettingsDestination;
use crate::site::model::{
    self, CertificateView, SecurityLevel, SecurityView, SiteAnswer, SitePanel, SiteSound,
};
use crate::site::parts::{
    Chip, Click, ExtensionCell, HIDDEN_ELEMENTS_WIDTH, PanelRow, SECTION_GAP, SECTION_TOP,
    SETTING_BADGE, SETTING_HEIGHT, SITE_PANEL_WIDTH, ZOOM_BAR, ZOOM_WIDTH, action_tile, caution,
    chip_button, click, emit_click, extension_tile, grid_columns, more_button, panel_header,
    panel_separator, section_label, setting_row, tile_grid, tile_row,
};
use crate::site::menus::SiteMenu;
use crate::site::prompts::PromptPlace;
use crate::site::seat::PanelPlace;
use crate::site::spec::{PanelSpec, Run, panel_spec};
use crate::site::{PageSurface, SiteMsg, SiteUi};
use crate::window::chrome::Chrome;
use ardia_theme::tokens::{bar_button, icon_button};

pub const MINE_SITE_EXTRAS: bool = !cfg!(test);
pub const PAGE_THEME: &str = "deonmbhpcodlmondanmbiphkpjledaai";
// mine: the built-in privacy feature; its popup holds the security levels.
pub const SECURITY: &str = "eakkagldaapmopjobijhpehcedidmeag";
pub const DOCUMENT_LOOKS: [(&str, &str); 4] = [
    ("auto", "Auto (follows Ardia)"),
    ("light", "Light"),
    ("dark", "Dark"),
    ("warm", "Warm"),
];

pub fn document_look_label(look: &str) -> (&'static str, &'static str) {
    let title = DOCUMENT_LOOKS
        .iter()
        .find(|(id, _)| *id == look)
        .map_or("Auto (follows Ardia)", |(_, title)| *title);
    let icon = if look == "dark" { "moon.fill" } else { "moon" };
    (icon, title)
}

pub fn page_theme_label(kind: Option<&str>) -> (&'static str, &'static str) {
    match kind {
        Some("dark") => ("moon.fill", "Dark mode on"),
        Some("filter") => ("moon.fill", "Inverted"),
        Some("theme") => ("moon.fill", "Styled"),
        Some("native") => ("moon", "Site is already dark"),
        Some(_) => ("moon", "Off"),
        None => ("moon", "Auto"),
    }
}

fn built_in_row(
    c: &Chrome,
    tab: &Tab,
    extension: &'static str,
    (icon, title, value): (&'static str, &'static str, &str),
) -> AnyElement {
    div()
        .relative()
        .child(setting_row(
            c,
            format!("site-{extension}"),
            icon,
            title,
            value.to_owned(),
            false,
            Some(close_then(
                c,
                vec![Msg::Extension {
                    tab: tab.id.clone(),
                    extension: extension.to_owned(),
                }],
            )),
        ))
        .child(crate::popovers::extensions::anchor_probe(
            &c.window.id,
            extension,
        ))
        .into_any_element()
}

pub fn is_youtube_video(url: &str) -> bool {
    url.starts_with("https://www.youtube.com/watch?")
        || url.starts_with("https://m.youtube.com/watch?")
}

fn transcript_tile(c: &Chrome, tab: &Tab) -> AnyElement {
    let close = close_then(c, Vec::new());
    let host = c.host.clone();
    let tab_id = tab.id.clone();
    action_tile(
        c,
        "site-transcript",
        "captions.bubble",
        "Copy Transcript",
        false,
        Rc::new(move |event, window, cx| {
            close(event, window, cx);
            host.copy_transcript(tab_id.clone());
        }),
    )
}

fn mine_local_file_tiles(c: &Chrome, file: std::path::PathBuf) -> Vec<AnyElement> {
    vec![
        action_tile(
            c,
            "site-reveal",
            "folder",
            "Show in Finder",
            false,
            close_then(c, vec![Msg::Reveal(file.to_string_lossy().into_owned())]),
        ),
        action_tile(
            c,
            "site-find",
            "text.magnifyingglass",
            "Find in Document",
            false,
            close_then(c, vec![Msg::Find(FindMsg::Open)]),
        ),
        action_tile(
            c,
            "site-print",
            "printer",
            "Print…",
            false,
            close_then(c, vec![Msg::command("print")]),
        ),
    ]
}

pub struct ConnectionLook {
    pub chip: &'static str,
    pub icon: &'static str,
    pub color: Option<Hsla>,
}

pub fn connection_look(level: SecurityLevel, destructive: Hsla) -> ConnectionLook {
    match level {
        SecurityLevel::Secure => ConnectionLook {
            chip: "Secure",
            icon: "lock.fill",
            color: None,
        },
        SecurityLevel::Local | SecurityLevel::None => ConnectionLook {
            chip: "Local Page",
            icon: "info.circle",
            color: None,
        },
        SecurityLevel::Mixed => ConnectionLook {
            chip: "Not Fully Secure",
            icon: "lock.open.trianglebadge.exclamationmark.fill",
            color: Some(caution()),
        },
        SecurityLevel::Insecure | SecurityLevel::CertificateError => ConnectionLook {
            chip: "Not Secure",
            icon: "lock.open.trianglebadge.exclamationmark.fill",
            color: Some(destructive),
        },
    }
}

pub fn connection_copy(security: Option<&SecurityView>) -> (&'static str, Option<String>) {
    let level = security.map_or(SecurityLevel::None, |s| s.level);
    let secure = level == SecurityLevel::Secure;
    let local = matches!(level, SecurityLevel::Local | SecurityLevel::None);
    let title = if secure {
        "Connection is secure"
    } else if local {
        "This is a local or internal page"
    } else {
        "Connection is not secure"
    };
    let detail = match level {
        SecurityLevel::CertificateError => Some(
            "The site's certificate isn't valid. Don't enter passwords or payment details."
                .to_owned(),
        ),
        SecurityLevel::Mixed => {
            Some("Parts of this page aren't secure (such as images).".to_owned())
        }
        SecurityLevel::Insecure => {
            Some("Don't enter sensitive information on this site.".to_owned())
        }
        SecurityLevel::Secure => security.and_then(|s| s.certificate.as_ref()).map(|cert| {
            format!(
                "Certificate issued by {}",
                cert.issuer_organizations
                    .first()
                    .filter(|o| !o.is_empty())
                    .cloned()
                    .unwrap_or_else(|| cert.issuer_common_name.clone())
            )
        }),
        _ => None,
    };
    (title, detail)
}

pub fn certificate_date(ms: f64) -> String {
    use chrono::{DateTime, Local};
    let Some(at) = DateTime::from_timestamp_millis(ms as i64) else {
        return "—".to_owned();
    };
    at.with_timezone(&Local).format("%b %-d, %Y").to_string()
}

pub fn certificate_rows(
    cert: &CertificateView,
    protocol: Option<&str>,
) -> Vec<(&'static str, String)> {
    let first = |a: &str, b: &str| {
        if a.is_empty() {
            b.to_owned()
        } else {
            a.to_owned()
        }
    };
    let mut rows = vec![
        (
            "Issued to",
            first(&cert.subject_common_name, &cert.subject_display_name),
        ),
        (
            "Organization",
            if cert.subject_organizations.is_empty() {
                "—".to_owned()
            } else {
                cert.subject_organizations.join(", ")
            },
        ),
        (
            "Issued by",
            first(&cert.issuer_common_name, &cert.issuer_display_name),
        ),
        ("Valid from", certificate_date(cert.valid_from)),
        ("Expires", certificate_date(cert.valid_until)),
    ];
    if let Some(protocol) = protocol.filter(|p| !p.is_empty()) {
        rows.push(("Protocol", protocol.to_owned()));
    }
    if let Some(sha) = cert.sha256.as_deref().filter(|s| !s.is_empty()) {
        rows.push(("SHA-256", model::certificate_fingerprint(sha)));
    }
    rows
}

fn close_then(c: &Chrome, msgs: Vec<Msg>) -> Click {
    let mut all = vec![Msg::CloseOverlays];
    all.extend(msgs);
    emit_click(c, all)
}

fn answer(tab: &TabId, answer: SiteAnswer) -> Msg {
    Msg::Site(SiteMsg::Answer(tab.clone(), answer))
}

pub fn video_state(c: &Chrome, tab: &Tab, data: &SitePanel) -> (bool, bool) {
    let pip = data.pip || c.host.media_pip_open(&tab.id);
    let video = data.video
        || pip
        || c.host
            .media_session(&tab.id)
            .is_some_and(|session| session.now.has_video);
    (pip, video)
}

pub fn site_sound(c: &Chrome, tab: &Tab, data: &SitePanel) -> SiteSound {
    SiteSound {
        site_muted: ardia_state::mute::site_muted(c.state, tab),
        sound_blocked: data
            .settings
            .as_ref()
            .and_then(|s| s.get("sound"))
            .is_some_and(|s| s.value == model::SettingValue::Block),
    }
}

fn live_featured(c: &Chrome, tab: &Tab, data: &SitePanel) -> Option<Vec<&'static str>> {
    let capture = c.host.media_access(&tab.id);
    data.settings.as_ref().map(|s| {
        model::featured_permissions(
            s,
            model::InUse {
                camera: capture.camera,
                microphone: capture.microphone,
                sound: ardia_state::mute::mute_state(c.state, tab).is_some() || tab.live.audible,
                autoplay: c.state.settings.block_autoplay_everywhere,
            },
        )
    })
}

pub fn featured_permissions(
    c: &Chrome,
    ui: &SiteUi,
    tab: &Tab,
    data: &SitePanel,
) -> Vec<&'static str> {
    ui.featured(&tab.id, || live_featured(c, tab, data))
}

pub fn menu_featured_permissions(c: &Chrome, tab: &Tab, data: &SitePanel) -> Vec<&'static str> {
    live_featured(c, tab, data).unwrap_or_default()
}

pub fn zoom_stepper(c: &Chrome, tab: &Tab) -> AnyElement {
    let p = c.p;
    let hint = |command: &str| crate::keybindings::hint(c.state, command);
    let with_hint = |title: &str, command: &str| match hint(command) {
        Some(keys) => format!("{title} ({keys})"),
        None => title.to_owned(),
    };
    let step = |step: i32| {
        c.emit.click(Msg::Zoom {
            tab: tab.id.clone(),
            step,
        })
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::XS))
        .child(
            div().debug_selector(|| "site-zoom-out".into()).child(
                IconButton::new("site-zoom-out", Icon::Minus, p)
                    .size(icon_button::L)
                    .glyph(bar_button::ICON_GLYPH)
                    .tooltip(with_hint("Zoom Out", "zoomOut"), p)
                    .on_click(step(-1)),
            ),
        )
        .child(
            div().debug_selector(|| "site-zoom-in".into()).child(
                IconButton::new("site-zoom-in", Icon::Plus, p)
                    .size(icon_button::L)
                    .glyph(bar_button::ICON_GLYPH)
                    .tooltip(with_hint("Zoom In", "zoomIn"), p)
                    .on_click(step(1)),
            ),
        )
        .into_any_element()
}

fn extensions_section(c: &Chrome, spec: &PanelSpec, columns: usize) -> Vec<AnyElement> {
    let cells: Vec<AnyElement> = spec
        .extensions
        .iter()
        .map(|item| {
            extension_tile(
                c,
                ExtensionCell {
                    id: item.id.clone().into(),
                    name: item.name.clone().into(),
                    icon: item.icon.clone(),
                    symbol: item.symbol,
                    dimmed: false,
                    menu: item.menu.clone(),
                },
                click({
                    let emit = c.emit.clone();
                    let msgs = item.msgs.clone();
                    move |event, window, cx| {
                        let anchor = crate::popovers::extensions::point_anchor(event.position());
                        for msg in msgs.iter().cloned() {
                            emit.send(msg.at_extension_anchor(anchor), window, cx);
                        }
                    }
                }),
            )
        })
        .collect();
    let manage = div()
        .debug_selector(|| "site-extensions-manage".into())
        .child(
            PushButton::new("site-extensions-manage", "Manage", c.p)
                .kind(ButtonKind::Link)
                .on_click({
                    let click = emit_click(c, spec.manage.clone());
                    move |event, window, cx| click(event, window, cx)
                }),
        )
        .into_any_element();
    vec![
        section_label(c, "Extensions", SECTION_TOP, SECTION_GAP, Some(manage)),
        tile_grid(columns, cells),
    ]
}

fn run_click(c: &Chrome, run: &Run) -> Click {
    match run {
        Run::Msgs(msgs) => emit_click(c, msgs.clone()),
        Run::Menu(target) => menu_click(c, target.clone()),
    }
}

pub fn site_controls_panel(
    c: &Chrome,
    ui: &SiteUi,
    tab: &Tab,
    data: &SitePanel,
    max_height: f32,
) -> AnyElement {
    let p = c.p;
    let spec = panel_spec(c, ui, tab, data);
    let web = model::site_origin(&tab.url).is_some();
    let tiles: Vec<AnyElement> = spec
        .actions
        .iter()
        .flat_map(|action| {
            let click = if action.id == "site-copy" && web {
                mine_copy_click(c, tab)
            } else {
                emit_click(c, action.msgs.clone())
            };
            let tile = action_tile(
                c,
                action.id,
                action.symbol,
                action.title,
                action.on,
                click,
            );
            let mut tiles = vec![tile];
            if action.id == "site-copy" {
                tiles.extend(mine_action_tiles(c, tab, web));
            }
            tiles
        })
        .collect();
    let columns = grid_columns(tiles.len());
    let top = if tiles.len() > 4 {
        tile_grid(4, tiles)
    } else {
        tile_row(tiles)
    };
    let customize = div()
        .pt(px(space::XS))
        .child(setting_row(
            c,
            "site-customize-address-bar",
            "pencil",
            crate::i18n::t("Customize address bar"),
            crate::i18n::t(crate::settings::rows::address_bar_choice(&c.state.settings).1),
            false,
            Some(emit_click(
                c,
                vec![
                    Msg::CloseOverlays,
                    Msg::SettingsTo(SettingsDestination::address_bar_action()),
                ],
            )),
        ))
        .into_any_element();
    let mut body: Vec<AnyElement> = vec![top, customize];
    body.extend(extensions_section(c, &spec, columns));
    if let Some(rows) = &spec.rows {
        body.push(section_label(
            c,
            "Settings",
            SECTION_TOP,
            SECTION_GAP - (SETTING_HEIGHT - SETTING_BADGE) / 2.0,
            None,
        ));
        for row in rows {
            body.push(setting_row(
                c,
                row.id.clone(),
                row.symbol,
                row.title.clone(),
                row.value.clone(),
                row.on,
                row.run.as_ref().map(|run| run_click(c, run)),
            ));
            if row.id == "site-blocker" {
                body.extend(mine_site_rows(c, tab, data));
            }
        }
    }
    if ardia_state::omnibox::url::mine_docview_copy(&tab.url) && tab.url.ends_with(".pdf") {
        body.push(section_label(
            c,
            "Settings",
            SECTION_TOP,
            SECTION_GAP - (SETTING_HEIGHT - SETTING_BADGE) / 2.0,
            None,
        ));
        let look = c.host.document_look();
        let (icon, value) = document_look_label(&look);
        body.push(setting_row(
            c,
            "site-document-look",
            icon,
            "Page Theme",
            value,
            look == "dark",
            Some(menu_click(
                c,
                MenuTarget::Site(SiteMenu::DocumentLook(tab.id.clone())),
            )),
        ));
    }
    let look = connection_look(spec.level, p.destructive);
    body.push(
        crate::primitives::list::divider(p, false, panel::INSET)
            .mt(px(if spec.rows.is_some() {
                space::M
            } else {
                space::XL
            }))
            .into_any_element(),
    );
    body.push(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(panel::INSET))
            .pt(px(space::ML))
            .pb(px(space::L))
            .child(chip_button(
                c,
                Chip {
                    id: "site-connection",
                    icon: look.icon,
                    title: look.chip.into(),
                    color: look.color,
                    open: false,
                    tooltip: Some("Connection Details".into()),
                },
                Some(menu_click(c, spec.connection.clone())),
            ))
            .child(more_button(c, menu_click(c, spec.more.clone())))
            .into_any_element(),
    );
    let content = div().flex().flex_col().pt(px(panel::INSET)).children(body);
    p.popover_panel("site-controls", radius::card())
        .debug_selector(|| "site-controls".into())
        .when(c.look.glass, |panel| {
            panel.p(px(crate::primitives::controls::POPOVER_BORDER))
        })
        .w(px(SITE_PANEL_WIDTH))
        .max_w_full()
        .max_h(px(max_height))
        .flex()
        .flex_col()
        .text_color(p.text)
        .child(
            div()
                .id("site-controls-scroll")
                .min_h(px(0.))
                .overflow_y_scroll()
                .track_scroll(&ui.controls_scroll)
                .child(content),
        )
        .into_any_element()
}

pub(crate) fn permission_value_title(
    kind: &str,
    data: &SitePanel,
    sound: SiteSound,
    everywhere: bool,
) -> &'static str {
    if data.settings.is_none() && kind != "sound" {
        return "…";
    }
    model::choice_title(
        kind,
        model::permission_value(kind, data.settings.as_ref(), sound, everywhere)
            .unwrap_or(model::SettingValue::Ask),
    )
}

fn menu_click(c: &Chrome, target: MenuTarget) -> Click {
    let emit = c.emit.clone();
    Rc::new(move |event, window, cx| {
        emit.send(
            Msg::Menu(Some((target.clone(), event.position()))),
            window,
            cx,
        )
    })
}

pub fn zoom_panel(c: &Chrome, ui: &SiteUi, tab: &Tab, place: PanelPlace) -> AnyElement {
    let p = c.p;
    let bar = ZOOM_BAR;
    let emit_in = c.emit.clone();
    let row = div()
        .id("site-zoom-panel-row")
        .h(px(bar))
        .pl(px(panel::INSET))
        .pr(px((bar - 28.0) / 2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::M))
        .on_hover(move |over, window, cx| {
            emit_in.send(Msg::Site(SiteMsg::ZoomHover(*over)), window, cx)
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(type_size::body()))
                .text_color(p.text)
                .child(format!("Zoom: {}", model::zoom_percent(tab.zoom))),
        )
        .child(zoom_stepper(c, tab))
        .child(
            div()
                .debug_selector(|| "site-zoom-panel-reset".into())
                .child(
                    PushButton::new("site-zoom-panel-reset", "Reset", p).on_click(c.emit.click(
                        Msg::Zoom {
                            tab: tab.id.clone(),
                            step: 0,
                        },
                    )),
                ),
        );
    let panel = p
        .command_panel("site-zoom-panel", radius::card())
        .debug_selector(|| "site-zoom-panel".into())
        .w(px(ZOOM_WIDTH))
        .text_color(p.text)
        .child(row);
    let _ = ui;
    place.hold(panel)
}

pub const LOOK_WIDTH: f32 = 240.0;

pub fn look_panel(c: &Chrome, tab: &Tab) -> AnyElement {
    let p = c.p;
    let website = model::site_origin(&tab.url).is_some();
    let hidden = c
        .host
        .site_panel(&tab.id)
        .hidden
        .map_or(0, |list| list.elements.len());
    let row = |id: &'static str, title: &'static str, icon: &'static str, msg: Msg| {
        PanelRow::new(id, title)
            .icon(icon)
            .on_click(close_then(c, vec![msg]))
            .render(c)
    };
    let panel = p
        .popover_panel("mine-look", radius::card())
        .debug_selector(|| "mine-look".into())
        .w(px(LOOK_WIDTH))
        .flex()
        .flex_col()
        .py(px(panel::ROW_INSET))
        .text_color(p.text);
    let panel = if website {
        let hide = if c.host.hiding_element(&tab.id) {
            "Stop Hiding"
        } else {
            "Hide Something…"
        };
        panel
            .child(row(
                "look-dark",
                "Dark Mode…",
                "moon",
                Msg::Extension {
                    tab: tab.id.clone(),
                    extension: PAGE_THEME.to_owned(),
                },
            ))
            .child(row(
                "look-boost",
                "Colors and Fonts…",
                "paintbrush",
                Msg::command("boostThisSite:look"),
            ))
            .child(row("look-hide", hide, "eye.slash", Msg::command("hideElement")))
            .when(hidden > 0, |this| {
                this.child(panel_separator(c)).child(row(
                    "look-restore",
                    "Bring Back Everything Hidden",
                    "eye",
                    Msg::command("showHiddenElements"),
                ))
            })
    } else {
        panel.child(
            div()
                .px(px(panel::INSET))
                .py(px(space::M))
                .text_size(px(type_size::small()))
                .text_color(p.text_secondary)
                .child("Open a website to change how it looks"),
        )
    };
    panel.into_any_element()
}

pub fn video_panel(c: &Chrome, tab: &Tab) -> AnyElement {
    let p = c.p;
    let row = |id: &'static str, title: &'static str, icon: &'static str, msg: Msg| {
        PanelRow::new(id, title)
            .icon(icon)
            .on_click(close_then(c, vec![msg]))
            .render(c)
    };
    p.popover_panel("mine-video", radius::card())
        .debug_selector(|| "mine-video".into())
        .w(px(LOOK_WIDTH))
        .flex()
        .flex_col()
        .py(px(panel::ROW_INSET))
        .text_color(p.text)
        .child(row("video-sharper", "Sharper Video…", "sparkles", Msg::command("videoEnhance")))
        .child(row("video-sound", "Sound…", "slider.horizontal.3", Msg::command("soundEq")))
        .child(row("video-stats", "Video Stats", "info.circle", Msg::command("statsOverlay")))
        .child(row("video-pip", "Picture in Picture", "pip.enter", Msg::Pip(tab.id.clone())))
        .into_any_element()
}

pub fn hidden_elements_panel(
    c: &Chrome,
    tab: &Tab,
    data: &SitePanel,
    place: PanelPlace,
) -> AnyElement {
    let p = c.p;
    let list = data.hidden.as_ref();
    let host = list.map(|l| l.host.clone()).unwrap_or_default();
    let elements = list.map(|l| l.elements.clone()).unwrap_or_default();
    let count = elements.len();
    let rows: Vec<AnyElement> = elements
        .iter()
        .map(|element| {
            let tip = if element.session {
                format!("{} (this private session only)", element.selector)
            } else {
                element.selector.clone()
            };
            PanelRow::new(
                format!("hidden:{}", element.filter),
                model::hidden_element_title(&element.selector),
            )
            .icon("eye.slash")
            .tooltip(tip)
            .accessory(
                PushButton::new(
                    gpui::ElementId::Name(format!("hidden-show:{}", element.filter).into()),
                    "Show",
                    p,
                )
                .on_click(c.emit.click(answer(
                    &tab.id,
                    SiteAnswer::RestoreHidden(vec![element.filter.clone()]),
                )))
                .into_any_element(),
            )
            .render(c)
        })
        .collect();
    let all: Vec<String> = elements.iter().map(|e| e.filter.clone()).collect();
    let panel = p
        .popover_panel("site-hidden-elements", radius::card())
        .debug_selector(|| "site-hidden-elements".into())
        .w(px(HIDDEN_ELEMENTS_WIDTH))
        .flex()
        .flex_col()
        .pt(px(panel::INSET))
        .pb(px(panel::ROW_INSET))
        .text_color(p.text)
        .child(panel_header(
            c,
            render_favicon(&c.favicon(tab), panel::ICON_SLOT, p),
            if host.is_empty() {
                "Hidden Elements".to_owned()
            } else {
                format!("Hidden on {}", display_host(&host))
            },
            Some(model::hidden_subtitle(list).into()),
        ))
        .when(count > 0, |this| {
            this.child(
                div()
                    .id("hidden-elements-list")
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
        })
        .child(panel_separator(c))
        .child(
            PanelRow::new(
                "hidden-hide-another",
                if count > 0 {
                    "Hide Another Element…"
                } else {
                    "Hide an Element…"
                },
            )
            .icon("eye.slash")
            .on_click(close_then(
                c,
                vec![answer(&tab.id, SiteAnswer::HideElement)],
            ))
            .render(c),
        )
        .when(count > 1, |this| {
            this.child(
                PanelRow::new("hidden-show-all", "Show All Again")
                    .icon("eye")
                    .on_click(emit_click(
                        c,
                        vec![answer(&tab.id, SiteAnswer::RestoreHidden(all))],
                    ))
                    .render(c),
            )
        });
    place.hold(panel)
}

pub fn site_button_place(place: &PromptPlace, width: f32) -> PanelPlace {
    let (left, top) = place.at(PageSurface::SiteButton, width);
    PanelPlace {
        left,
        top,
        drop: 0.0,
        bottom: top,
        from_right: place.anchor.url_left.is_some() || place.anchor.sidebar_right,
    }
}

fn mine_copy_click(c: &Chrome, tab: &Tab) -> Click {
    let copy_link = close_then(c, vec![Msg::command("copyUrl")]);
    let copy_mla = close_then(c, Vec::new());
    let host = c.host.clone();
    let cited = tab.id.clone();
    Rc::new(move |event, window, cx| {
        if event.modifiers().alt {
            copy_mla(event, window, cx);
            host.copy_mla(cited.clone());
        } else {
            copy_link(event, window, cx);
        }
    })
}

fn mine_action_tiles(c: &Chrome, tab: &Tab, web: bool) -> Vec<AnyElement> {
    let mut tiles = Vec::new();
    if web {
        tiles.push(action_tile(
            c,
            "site-full-page",
            "camera.viewfinder",
            "Capture Full Page",
            false,
            close_then(c, vec![Msg::command("captureFullPage")]),
        ));
    }
    if is_youtube_video(&tab.url) {
        tiles.push(transcript_tile(c, tab));
    }
    if let Some(file) = ardia_state::omnibox::url::mine_local_file(&tab.url) {
        tiles.extend(mine_local_file_tiles(c, file));
    }
    tiles
}

fn mine_site_rows(c: &Chrome, tab: &Tab, data: &SitePanel) -> Vec<AnyElement> {
    let url = &tab.url;
    let web = model::site_origin(url).is_some();
    let mut body = Vec::new();
    if MINE_SITE_EXTRAS && let Some(host) = crate::boosts::boost_host(tab) {
        let on = c.state.boosts_of(&tab.profile_id).iter().filter(|boost| boost.enabled && boost.matches_host(&host)).count();
        body.push(setting_row(
            c,
            "site-boosts-row",
            "paintbrush.fill",
            "Boosts",
            if on == 0 { "Colors, fonts, size, zap and code".to_owned() } else { format!("{on} on for this site") },
            on > 0,
            Some(close_then(c, vec![Msg::command("boostThisSite")])),
        ));
    }
    if MINE_SITE_EXTRAS && web {
        body.push(setting_row(
            c,
            "site-hide-items",
            "wand.and.stars",
            "Hide Distracting Items",
            "Click things on the page to hide them",
            false,
            Some(close_then(c, vec![Msg::command("hideElement")])),
        ));
    }
    let hidden_count = data.hidden.as_ref().map_or(0, |list| list.elements.len());
    if MINE_SITE_EXTRAS && hidden_count > 0 {
        body.push(setting_row(
            c,
            "site-hidden-elements",
            "eye.slash",
            "Hidden Elements",
            format!("{hidden_count} hidden · click to choose"),
            true,
            Some(close_then(
                c,
                vec![Msg::TogglePopover(ardia_state::windows::Popover::Custom(
                    crate::site::render::HIDDEN_ELEMENTS_POPOVER.to_owned(),
                ))],
            )),
        ));
    }
    let trackers = if MINE_SITE_EXTRAS && data.blocker.is_some_and(|b| b.enabled && !b.allowed) {
        c.host.blocked_trackers(&tab.url)
    } else {
        Vec::new()
    };
    if !trackers.is_empty() {
        let shown: Vec<String> = trackers.iter().take(4).map(|(name, n)| format!("{name} {n}")).collect();
        let more = trackers.len().saturating_sub(4);
        let value = if more > 0 { format!("{} · +{more} more", shown.join(" · ")) } else { shown.join(" · ") };
        body.push(setting_row(
            c,
            "site-blocked-trackers",
            "eye.slash",
            "Trackers Blocked Here",
            value,
            false,
            None,
        ));
    }
    if web {
        let (icon, value) = page_theme_label(c.host.page_theme(&tab.id).as_deref());
        let docs = MINE_SITE_EXTRAS && c.host.docs_look(&tab.id) == Some(true);
        let value = if docs { format!("{value} · Docs Look") } else { value.to_string() };
        body.push(built_in_row(
            c,
            tab,
            PAGE_THEME,
            (icon, "Page Theme", &value),
        ));
    }
    if MINE_SITE_EXTRAS && web {
        body.push(built_in_row(
            c,
            tab,
            SECURITY,
            ("shield", "Security Level", "Standard, Strict or Maximum"),
        ));
    }
    if MINE_SITE_EXTRAS && web && !tab.profile_id.is_incognito() {
        let on = c.host.forgets_site(&tab.id);
        let host = c.host.clone();
        let tab_id = tab.id.clone();
        body.push(setting_row(
            c,
            "site-forget",
            "flame",
            "Forget When Closed",
            if on { "On" } else { "Off" },
            on,
            Some(Rc::new(move |_, _, _| {
                host.toggle_forget_site(tab_id.clone())
            })),
        ));
    }
    if MINE_SITE_EXTRAS && web && !tab.profile_id.is_incognito() && c.window.kind != ardia_state::windows::WindowKind::LittleArdia {
        let made = c.host.made_app(&tab.id);
        let close = close_then(c, Vec::new());
        let host = c.host.clone();
        let tab_id = tab.id.clone();
        body.push(setting_row(
            c,
            "site-app-window",
            "macwindow",
            "Make App…",
            match &made {
                Some(name) => format!("{name} · change its name or icon"),
                None => "Own icon and window, in your Dock".to_owned(),
            },
            made.is_some(),
            Some(Rc::new(move |event, window, cx| {
                close(event, window, cx);
                host.make_app(tab_id.clone());
            })),
        ));
    }
    if MINE_SITE_EXTRAS && web && !tab.profile_id.is_incognito() {
        let home = c.host.site_home(&tab.id);
        let host = c.host.clone();
        let tab_id = tab.id.clone();
        let value = match &home {
            Some(name) => format!("Always opens in {name}"),
            None => "Off".to_owned(),
        };
        body.push(setting_row(
            c,
            "site-home",
            "person.2",
            "Keep in This Space",
            value,
            home.is_some(),
            Some(Rc::new(move |_, _, _| host.toggle_site_home(tab_id.clone()))),
        ));
    }
    if MINE_SITE_EXTRAS && web {
        let on = c.host.unlocks_site(&tab.id);
        let host = c.host.clone();
        let tab_id = tab.id.clone();
        body.push(setting_row(
            c,
            "site-unlock",
            "clipboard",
            "Allow Copy & Paste",
            if on { "On" } else { "Off" },
            on,
            Some(Rc::new(move |_, _, _| {
                host.toggle_unlock_site(tab_id.clone())
            })),
        ));
    }
    if MINE_SITE_EXTRAS && web {
        for toggle in c.host.site_toggles(&tab.id) {
            let host = c.host.clone();
            let tab_id = tab.id.clone();
            body.push(setting_row(
                c,
                format!("site-toggle:{}", toggle.id),
                toggle.icon,
                toggle.title,
                toggle.value,
                toggle.on,
                Some(Rc::new(move |_, _, _| {
                    host.flip_site_toggle(tab_id.clone(), toggle.id)
                })),
            ));
        }
    }
    body
}
