#[path = "../policy.rs"]
mod shared;
pub use shared::*;

use ardia_engine::KeyChord;

pub fn reserved_chords(bar: &ardia_engine::macos::menu::MenuBar) -> Vec<KeyChord> {
    bar.commands()
        .into_iter()
        .filter(|item| RESERVED_COMMANDS.contains(&item.command.as_str()))
        // mine: a page that uses ⌘S (Google Docs) keeps it; others still hide the tabs.
        .filter(|item| item.command != "toggleSidebar")
        .filter_map(|item| {
            let shortcut = item.shortcut.as_ref()?;
            Some(KeyChord::new(
                shortcut.key.clone(),
                ardia_engine::Modifiers(shortcut.modifiers),
            ))
        })
        .chain(std::iter::once(mac_safe_mode_chord()))
        .collect()
}

#[cfg(test)]
mod mine_policy_tests {
    use super::*;
    use ardia_engine::{KeyChord, Modifiers};
    use crate::policy::mine_saves_by_itself;

    #[test]
    fn mine_google_docs_gives_up_cmd_s_and_other_editors_keep_it() {
        assert!(mine_saves_by_itself("https://docs.google.com/document/d/1/edit"));
        assert!(mine_saves_by_itself("https://docs.google.com/spreadsheets/d/1/edit"));
        assert!(!mine_saves_by_itself("https://www.overleaf.com/project/1"));
        assert!(!mine_saves_by_itself("https://evil.com/docs.google.com"));
    }

    #[test]
    fn mine_a_page_gets_cmd_s_before_auto_hide_tabs() {
        let bar = ardia_engine::macos::menu::dia_menu_bar(&Default::default());
        let reserved = reserved_chords(&bar);
        assert!(!reserved.contains(&KeyChord::new("s", Modifiers::COMMAND)));
        assert!(reserved.contains(&KeyChord::new("t", Modifiers::COMMAND)));
    }
}
