//! mine: Picture in Picture for the calls Chromium leaves out. It opens a call's own small window only while the page
//! uses the camera or microphone, and never for a site without one. So when a call is left and nothing opened, open it
//! here: the page's own window when it has one, else its biggest video (the shared screen or whoever speaks).

use std::collections::HashSet;
use std::time::Duration;

use ardia_state::tab_use::TabUse;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, TabId};
use ardia_ui::live::meeting_of;
use serde::Deserialize;

use crate::coordinator::{AppCoordinator, press_clock_seconds};
use crate::mine_kit::asset;

/// Chromium goes first: its window opens within a few tens of milliseconds of leaving.
const AFTER_CHROMIUM: Duration = Duration::from_millis(900);

#[derive(Deserialize)]
struct Seen {
    people: u32,
}

fn may_be_a_call(tab: &Tab) -> bool {
    tab.live.audible
        || tab.live.in_use.contains(TabUse::PLAYING)
        || tab.live.in_use.contains(TabUse::CAPTURING)
        || meeting_of(&tab.url).is_some()
}

impl AppCoordinator {
    pub(crate) fn mine_calls_left(&self, state: &BrowserState, left: &[TabId], shown: &HashSet<TabId>) {
        let back = {
            let media = &mut self.bridge.lock().media;
            let back = media.mine_call_pip.take_if(|tab| shown.contains(tab));
            back.filter(|tab| media.book.pip_open.contains(tab))
        };
        if let Some(tab) = back {
            // Not from inside reconcile: closing publishes the tab's state again.
            self.later_under("ardia-call-pip", crate::counted::token(), Duration::ZERO, move |me| {
                if me.media_pip_open_for(&tab) {
                    me.toggle_pip_for(tab);
                }
            });
        }
        if !state.settings.auto_picture_in_picture {
            return;
        }
        for tab in left {
            if state.tab(tab.as_str()).is_some_and(|tab| may_be_a_call(tab)) {
                let tab = tab.clone();
                self.later_under("ardia-call-pip", crate::counted::token(), AFTER_CHROMIUM, move |me| {
                    me.mine_open_call_pip(tab);
                });
            }
        }
    }

    /// Still away from it, still wanted, and no small window is open (there is only ever one).
    fn mine_call_wants_pip(&self, tab: &TabId) -> bool {
        let state = self.store().snapshot();
        !self.is_shutting_down()
            && state.settings.auto_picture_in_picture
            && state.tab(tab.as_str()).is_some()
            && self.bridge.lock().media.book.pip_open.is_empty()
            && !self.shown_or_mounted_everywhere(&state).contains(tab)
    }

    fn mine_open_call_pip(&self, tab: TabId) {
        if !self.mine_call_wants_pip(&tab) {
            return;
        }
        let url = self.store().snapshot().tab(tab.as_str()).map(|t| t.url.clone());
        let known_call = url.is_some_and(|url| meeting_of(&url).is_some());
        let allowed = self.mine_auto_pip_allowed(&tab);
        let people = self.evaluate_page_within(&tab, asset!("call/remote.js"), Duration::from_secs(3));
        let me = self.weak();
        self.spawn(async move {
            if !allowed.await {
                return;
            }
            let people = people.await.and_then(crate::mine_kit::posted::<Seen>);
            let in_call = known_call || people.is_some_and(|seen| seen.people > 0);
            let entered = {
                let Some(me) = me.upgrade().filter(|me| in_call && me.mine_call_wants_pip(&tab)) else {
                    return;
                };
                let (Some(engine_tab), Some(engine)) = (me.engine_tab(&tab), me.engine()) else {
                    return;
                };
                me.bridge.lock().media.mine_call_pip = Some(tab.clone());
                engine.enter_pip(engine_tab, press_clock_seconds())
            };
            // The page's own window ("session") reports itself later; anything else has opened by now or never will.
            let entered = entered.await;
            if !entered.as_ref().is_ok_and(|entry| entry.opened || entry.route == "session") {
                log::debug!("a call's picture in picture didn't start: {entered:?}");
                if let Some(me) = me.upgrade() {
                    me.bridge.lock().media.mine_call_pip.take_if(|ours| *ours == tab);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_the_call_script_is_never_refused() {
        assert!(crate::page_script::posts_its_result(asset!("call/remote.js")));
        assert!(crate::page_script::posts_only_strings(asset!("call/remote.js")));
    }
}
