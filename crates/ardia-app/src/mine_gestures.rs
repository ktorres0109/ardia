//! mine: what mine_gestures.js in every page asks the browser to do (Option + drag, pinch in, Shift + right-click).

use std::sync::{Mutex, Weak};

use ardia_engine::EngineTabId;
use ardia_state::{Action, TabId};
use ardia_state::actions::NewTab;

use crate::coordinator::AppCoordinator;
use gpui::ScrollPhase;

#[derive(Debug, PartialEq)]
enum Asked {
    NewTab,
    Close,
    Tabs,
    Pull,
    Peek(String),
}

#[derive(Default)]
struct Fingers {
    down: bool,
    waiting: Option<TabId>,
}

impl Fingers {
    fn moved(&mut self, phase: ScrollPhase) -> Option<TabId> {
        match phase {
            ScrollPhase::None => None,
            ScrollPhase::Ended | ScrollPhase::Cancelled => {
                self.down = false;
                self.waiting.take()
            }
            _ => {
                self.down = true;
                None
            }
        }
    }

    fn wait(&mut self, tab: &TabId) -> bool {
        self.waiting = self.down.then(|| tab.clone());
        self.down
    }
}

static FINGERS: Mutex<Fingers> = Mutex::new(Fingers { down: false, waiting: None });

fn fingers_script(down: bool) -> String {
    format!("window.mineFingers?.({down}); post(\"result\", \"null\");")
}

pub(crate) fn fingers(phase: ScrollPhase) {
    let lifted = FINGERS.lock().unwrap().moved(phase);
    let (Some(tab), Some(me)) = (lifted, crate::scroll_zoom::coordinator().get().and_then(Weak::upgrade)) else {
        return;
    };
    me.mine_tell_fingers(&tab, false);
}

fn asked(json: &str) -> Option<Asked> {
    let message: serde_json::Value = serde_json::from_str(json).ok()?;
    match message.get("do")?.as_str()? {
        "newTab" => Some(Asked::NewTab),
        "close" => Some(Asked::Close),
        "tabs" => Some(Asked::Tabs),
        "pull" => Some(Asked::Pull),
        "peek" => {
            let link = message.get("link")?.as_str()?;
            (link.starts_with("https://") || link.starts_with("http://"))
                .then(|| Asked::Peek(link.to_owned()))
        }
        _ => None,
    }
}

impl AppCoordinator {
    /// Only a page somebody is looking at can ask, so a tab in the background can't open or close anything.
    pub(crate) fn mine_gesture(&self, engine_tab: EngineTabId, json: &str) {
        if let Some(tab) = self.state_tab(engine_tab) {
            self.mine_gesture_from(tab, json);
        }
    }

    fn mine_tell_fingers(&self, tab: &TabId, down: bool) {
        if crate::webkit::page::has(tab) {
            let _ = self.evaluate_page_within(tab, &fingers_script(down), std::time::Duration::from_secs(2));
        } else if let (Some(engine), Some(engine_tab)) = (self.engine(), self.engine_tab(tab)) {
            let _ = engine.call_page(engine_tab, "mineFingers", &down.to_string());
        }
    }

    pub(crate) fn mine_gesture_from(&self, tab: TabId, json: &str) {
        let Some(asked) = asked(json) else {
            return;
        };
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let shown = state
            .window(listed.window_id.as_str())
            .is_some_and(|w| {
                w.profile_id == listed.profile_id
                    && w.active_tab_ids.get(&listed.profile_id) == Some(&tab)
            });
        if !shown {
            return;
        }
        let window = listed.window_id.clone();
        let done = match asked {
            Asked::NewTab => self.dispatch_action(Action::NewTab {
                window,
                tab: NewTab {
                    profile: Some(listed.profile_id.clone()),
                    after: Some(tab),
                    ..NewTab::default()
                },
            }),
            Asked::Close => self.dispatch_action(Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            }),
            Asked::Peek(url) => self.dispatch_action(Action::OpenPeek {
                window,
                url,
                source: Some(tab),
            }),
            Asked::Pull => {
                if FINGERS.lock().unwrap().wait(&tab) {
                    self.mine_tell_fingers(&tab, true);
                }
                return;
            }
            Asked::Tabs => {
                if let Err(problem) = self.for_ui(Some(window), "tabSwitcher", Some("overview")) {
                    log::warn!("the pinch tab overview didn't open: {problem}");
                }
                return;
            }
        };
        if let Err(problem) = done {
            log::warn!("a page gesture did nothing: {problem:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Fingers, asked};
    use gpui::ScrollPhase;
    use ardia_state::TabId;

    #[test]
    fn mine_the_fingers_script_is_never_refused() {
        assert!(crate::page_script::refused(&super::fingers_script(true)).is_none());
    }

    #[test]
    fn mine_a_gesture_opens_and_closes_tabs_as_the_keys_do() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = crate::tab_lifecycle::tests::World::new(1);
        let app = &world.app;
        let active = || {
            let state = app.store().snapshot();
            let window = state.window_order[0].clone();
            state.active_tab(window.as_str()).unwrap().id.clone()
        };
        app.mine_gesture_from(world.front.clone(), r#"{"do":"newTab"}"#);
        let opened = active();
        assert_ne!(opened, world.front);
        assert!(app.bridge.lock().new_tab_pages.mine_settled.contains(&opened));
        app.dispatch_quietly(ardia_state::Action::ActivateTab { tab: world.front.clone() });
        world.pump();
        assert!(app.engine_tab(&world.front).is_some());
        app.mine_gesture_from(world.front.clone(), r#"{"do":"close"}"#);
        assert!(app.engine_tab(&world.front).is_none());
    }

    #[test]
    fn mine_a_pull_waits_for_the_fingers_to_lift_and_never_for_a_mouse_wheel() {
        let tab = TabId::from("a");
        let mut fingers = Fingers::default();
        assert_eq!(fingers.moved(ScrollPhase::None), None);
        assert!(!fingers.wait(&tab));
        assert_eq!(fingers.moved(ScrollPhase::Began), None);
        assert!(fingers.wait(&tab));
        assert_eq!(fingers.moved(ScrollPhase::Changed), None);
        assert_eq!(fingers.moved(ScrollPhase::Ended), Some(tab.clone()));
        assert_eq!(fingers.moved(ScrollPhase::Ended), None);
        assert!(!fingers.wait(&tab));
    }

    #[test]
    fn mine_a_page_gesture_only_asks_for_known_things_and_peeks_only_web_links() {
        assert_eq!(asked(r#"{"do":"newTab"}"#), Some(Asked::NewTab));
        assert_eq!(asked(r#"{"do":"close"}"#), Some(Asked::Close));
        assert_eq!(asked(r#"{"do":"tabs"}"#), Some(Asked::Tabs));
        assert_eq!(
            asked(r#"{"do":"peek","link":"https://b.example/x?q=1"}"#),
            Some(Asked::Peek("https://b.example/x?q=1".into()))
        );
        assert_eq!(asked(r#"{"do":"peek","link":"javascript:alert(1)"}"#), None);
        assert_eq!(asked(r#"{"do":"peek"}"#), None);
        assert_eq!(asked(r#"{"do":"quit"}"#), None);
        assert_eq!(asked("nonsense"), None);
    }
}
