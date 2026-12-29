use std::cell::RefCell;
use std::collections::HashMap;

use ardia_state::TabId;
use ardia_state::tabs::Tab;
use gpui::{
    AnyElement, App, ElementId, EntityId, Hsla, IntoElement, ParentElement, SharedString, Styled,
    Window, WindowId, div, prelude::*,
};
use smallvec::SmallVec;

use crate::content::load_fill::FieldLoadFill;
use crate::primitives::a11y::{Accessible, Role};
use crate::scale::px;
use crate::window::layout::Rect;

#[derive(Clone, Debug, PartialEq)]
pub struct FieldLoad {
    pub tab: TabId,
    pub loading: bool,
    pub progress: f32,
}

impl FieldLoad {
    pub fn of(tab: &Tab) -> Self {
        FieldLoad {
            tab: tab.id.clone(),
            loading: tab.live.loading,
            progress: tab.live.progress,
        }
    }
}

#[derive(Default)]
struct Live {
    load: Option<FieldLoad>,
    #[cfg(test)]
    drawn: Option<FieldLoad>,
    views: SmallVec<[EntityId; 2]>,
}

thread_local! {
    static LIVE: RefCell<HashMap<WindowId, Live>> = RefCell::new(HashMap::new());
}

pub fn publish(window: WindowId, load: Option<FieldLoad>, cx: &mut App) -> bool {
    let views = LIVE.with_borrow_mut(|live| {
        let entry = live.entry(window).or_default();
        if entry.load == load {
            return SmallVec::new();
        }
        entry.load = load;
        std::mem::take(&mut entry.views)
    });
    for view in &views {
        cx.notify(*view);
    }
    !views.is_empty()
}

pub fn publish_active(
    window: WindowId,
    state: &ardia_state::BrowserState,
    browser: &ardia_state::WindowId,
    cx: &mut App,
) -> bool {
    let load = state
        .active_tab(browser.as_str())
        .map(|tab| FieldLoad::of(tab));
    publish(window, load, cx)
}

pub fn forget(window: WindowId) {
    LIVE.with_borrow_mut(|live| live.remove(&window));
}

#[cfg(test)]
pub fn drawn(window: WindowId) -> Option<FieldLoad> {
    LIVE.with_borrow(|live| live.get(&window).and_then(|entry| entry.drawn.clone()))
}

#[derive(Clone, PartialEq)]
struct LiveFill {
    shown: FieldLoad,
    width: f32,
    height: f32,
    color: Hsla,
    radius: f32,
}

pub const LINE_HEIGHT: f32 = 3.0;

pub fn top_line(tab: &Tab, page: Rect, corner: f32, color: Hsla) -> AnyElement {
    let width = (page.w - 2.0 * corner).max(0.0);
    div()
        .id("loading-line")
        .debug_selector(|| "loading-line".into())
        .when(tab.live.loading, |this| {
            this.a11y(Role::ProgressIndicator, "Loading page")
        })
        .absolute()
        .top(px(page.y))
        .left(px(page.x + corner))
        .w(px(width))
        .h(px(LINE_HEIGHT))
        .child(fill(tab, width, LINE_HEIGHT, color, LINE_HEIGHT / 2.0))
        .into_any_element()
}

fn fill(tab: &Tab, width: f32, height: f32, color: Hsla, radius: f32) -> AnyElement {
    let style = gpui::StyleRefinement::default().absolute().inset_0();
    crate::primitives::ambient::isolated(
        ElementId::Name(SharedString::from(format!("top-load-live:{}", tab.id))),
        style,
        LiveFill {
            shown: FieldLoad::of(tab),
            width,
            height,
            color,
            radius,
        },
        draw,
    )
    .into_any_element()
}

fn draw(fill: &LiveFill, window: &mut Window, _cx: &mut App) -> AnyElement {
    let key = window.window_handle().window_id();
    let view = window.current_view();
    let shown = LIVE.with_borrow_mut(|live| {
        let entry = live.entry(key).or_default();
        if !entry.views.contains(&view) {
            entry.views.push(view);
        }
        let shown = entry
            .load
            .as_ref()
            .filter(|load| load.tab == fill.shown.tab)
            .unwrap_or(&fill.shown)
            .clone();
        #[cfg(test)]
        {
            entry.drawn = Some(shown.clone());
        }
        shown
    });
    FieldLoadFill {
        id: ElementId::Name(SharedString::new_static("top-load-fill")),
        loading: shown.loading,
        progress: shown.progress,
        width: fill.width,
        height: fill.height,
        color: fill.color,
        radius: fill.radius,
        line: true,
    }
    .into_any_element()
}
