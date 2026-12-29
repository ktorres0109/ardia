use std::sync::Arc;

use ardia_engine::{
    BrowserEngine, ContextMenuItem, ContextMenuTarget, EngineBackend, EngineError, EngineTabId,
    GlobalCommand,
};
use ardia_state::BrowserState;
use ardia_state::omnibox::engines::engine_by_id;
use ardia_ui::UiHost;
use serde_json::Value;

use crate::coordinator::AppCoordinator;
use crate::mine_clip::To;

pub const SEARCH_ITEM: &str = "search";
const PLUGIN_MENU: &str = "ardia.pluginPageMenu";
const CHROME_SEARCH: &str = "search";
pub use ardia_webkit::context_menu::selection_label;

pub fn selection_items(state: &BrowserState, target: &ContextMenuTarget) -> Vec<ContextMenuItem> {
    match target {
        ContextMenuTarget::Selection(text) if !text.trim().is_empty() => vec![ContextMenuItem {
            id: SEARCH_ITEM.to_owned(),
            title: format!(
                "Search {} for “{}”",
                state.default_search_engine().name,
                selection_label(text)
            ),
            replaces: Some(CHROME_SEARCH.to_owned()),
        }],
        _ => Vec::new(),
    }
}

// mine: Read Aloud and the Markdown rows, built in (they replaced two extensions).
// bridge.mm groups the Markdown rows into one submenu by these exact titles.
fn mine_items(target: &ContextMenuTarget) -> Vec<ContextMenuItem> {
    let selected = match target {
        ContextMenuTarget::Selection(text) if text.trim().is_empty() => return Vec::new(),
        ContextMenuTarget::Selection(_) => true,
        ContextMenuTarget::Page(_) => false,
    };
    let what = if selected { "Selection" } else { "Page" };
    let mut rows = vec![
        ("mine-listen", format!("Read {what} Aloud")),
        ("mine-highlight", "Highlight".to_owned()),
        ("mine-md-copy", "Copy page as Markdown".to_owned()),
        ("mine-md-selection", "Copy selection as Markdown".to_owned()),
        ("mine-md-save", "Save as .md".to_owned()),
        ("mine-md-zip", "Save as .zip with images".to_owned()),
        ("mine-md-full", "Copy full page as Markdown".to_owned()),
        ("mine-later", "Archive and Keep Open".to_owned()),
        ("mine-later-close", "Archive Tab".to_owned()),
        ("mine-app", "Make App…".to_owned()),
    ];
    rows.retain(|(id, _)| match *id {
        "mine-md-selection" | "mine-highlight" => selected,
        "mine-app" => !selected,
        _ => true,
    });
    rows.into_iter()
        .map(|(id, title)| ContextMenuItem { id: id.to_owned(), title, replaces: None })
        .collect()
}

fn flag(modifiers: &Value, key: &str) -> bool {
    modifiers.get(key).and_then(Value::as_bool).unwrap_or(false)
}

impl AppCoordinator {
    pub(crate) fn apply_selection_search(&self, state: &BrowserState, engine: &dyn BrowserEngine) {
        if !matches!(
            engine.backend(),
            EngineBackend::Linux | EngineBackend::Windows
        ) {
            return;
        }
        let settings = &state.settings;
        let last = {
            let mut bridge = self.bridge.lock();
            if bridge
                .search_settings_sent
                .as_ref()
                .is_some_and(|last| Arc::ptr_eq(last, settings))
            {
                return;
            }
            bridge.search_settings_sent.replace(settings.clone())
        };
        if last.is_some_and(|last| {
            last.search_engine == settings.search_engine
                && last.custom_search_url == settings.custom_search_url
                && last.custom_search_engines == settings.custom_search_engines
                && last.extension_search_engines == settings.extension_search_engines
        }) {
            return;
        }
        let provider = engine_by_id(&state.search_engines(), &settings.search_engine);
        if let Err(error) = engine.global(GlobalCommand::SetDefaultSearchEngine {
            name: provider.name,
            keyword: provider.keyword,
            url: provider.url,
        }) {
            log::debug!("Could not set the page menu search engine: {error}");
            if !matches!(
                error,
                EngineError::Unsupported(_) | EngineError::Service { .. }
            ) {
                self.bridge.lock().search_settings_sent = None;
            }
        }
    }

    pub fn context_menu_items_for(
        &self,
        tab: EngineTabId,
        target: &ContextMenuTarget,
    ) -> Vec<ContextMenuItem> {
        let mut items = match target {
            ContextMenuTarget::Page(_) => self.page_menu_items(tab),
            ContextMenuTarget::Selection(_) => selection_items(&self.store().snapshot(), target),
        };
        items.extend(mine_items(target));
        items
    }

    fn page_menu_items(&self, tab: EngineTabId) -> Vec<ContextMenuItem> {
        let Some(tab) = self.state_tab(tab) else {
            return Vec::new();
        };
        let mut items: Vec<_> = self
            .translate_page_menu_item(&tab)
            .map(|(id, title)| ContextMenuItem {
                id: id.to_owned(),
                title,
                replaces: None,
            })
            .into_iter()
            .collect();
        let state = self.store().snapshot();
        if let Some(window) = state
            .tab(tab.as_str())
            .and_then(|tab| state.windows.get(&tab.window_id))
            && window.kind != ardia_state::windows::WindowKind::LittleArdia
            && ardia_ui::chrome_slots::shown_for(
                ardia_ui::chrome_slots::SlotId::MenusPage,
                window.id.as_str(),
                Some(tab.as_str()),
            )
        {
            items.push(ContextMenuItem {
                id: PLUGIN_MENU.into(),
                title: "Plugin actions…".into(),
                replaces: None,
            });
        }
        items
    }

    pub(crate) fn context_menu_command(
        &self,
        tab: EngineTabId,
        item: &str,
        text: &str,
        modifiers: &Value,
    ) {
        if item.starts_with("mine-") {
            if let Some(tab) = self.state_tab(tab) {
                match item {
                    "mine-md-copy" => self.mine_export(&tab, "article", To::Clipboard),
                    "mine-md-selection" => self.mine_export(&tab, "selection", To::Clipboard),
                    "mine-md-save" => self.mine_export(&tab, "article", To::File),
                    "mine-md-zip" => self.mine_export(&tab, "article", To::Zip),
                    "mine-md-full" => self.mine_export(&tab, "full", To::Clipboard),
                    "mine-listen" => self.mine_listen(&tab, true),
                    "mine-later" => self.mine_library_save(&tab, false),
                    "mine-later-close" => self.mine_library_save(&tab, true),
                    "mine-app" => self.mine_make_app(&tab),
                    "mine-highlight" => self.mine_library_highlight(&tab, text),
                    _ => {}
                }
            }
            return;
        }
        if item == PLUGIN_MENU {
            if let Some(tab) = self.state_tab(tab) {
                self.effect(crate::coordinator::ShellEffect::PluginPageMenu(tab));
            }
            return;
        }
        if let Some(state_tab) = self.state_tab(tab)
            && let Some(me) = self.weak().upgrade()
            && me.translate_page_menu_command(state_tab, item)
        {
            return;
        }
        if item != SEARCH_ITEM {
            return;
        }
        let query = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if query.is_empty() {
            return;
        }
        let Some(tab) = self.state_tab(tab) else {
            return;
        };
        let Some(window) = self.window_of(&tab) else {
            return;
        };
        let url = self
            .store()
            .snapshot()
            .default_search_engine()
            .search_url(&query);
        let mode = ardia_ui::site::selection_open_mode(
            flag(modifiers, "metaKey"),
            flag(modifiers, "shiftKey"),
            flag(modifiers, "altKey"),
        );
        ardia_telemetry::counts::count("context_menu_selection_searches");
        if let Some(me) = self.weak().upgrade() {
            let host: Arc<dyn UiHost> = me;
            ardia_ui::pages::bookmarks::open::open_url(&host, &window, &url, mode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_webkit::context_menu::LABEL_LIMIT;

    #[test]
    fn a_long_selection_is_cut_at_a_word_like_the_old_label() {
        assert_eq!(selection_label("  hello\n  world "), "hello world");
        let long = "the quick brown fox jumps over the lazy dog and keeps running far away";
        let label = selection_label(long);
        assert_eq!(label, "the quick brown fox jumps over the lazy dog and…");
        assert!(label.ends_with('…'));
        assert!(label.chars().count() <= LABEL_LIMIT + 1);
        assert!(!label.trim_end_matches('…').ends_with(' '));
        let unbroken = "a".repeat(80);
        assert_eq!(selection_label(&unbroken).chars().count(), LABEL_LIMIT + 1);
    }
}
