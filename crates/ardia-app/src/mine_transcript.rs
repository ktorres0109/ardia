//! mine: Copy YouTube Transcript. The page reads its own captions; the text is put together and copied here.

use std::time::Duration;

use ardia_state::TabId;
use serde::Deserialize;

use crate::coordinator::{AppCoordinator, ShellEffect};
use crate::mine_kit::asset;

const ICON: &str = "captions.bubble";

#[derive(Deserialize)]
struct Transcript {
    title: String,
    video: String,
    lines: Vec<(String, String)>,
}

fn text(found: &Transcript) -> Option<String> {
    let lines: Vec<String> = found
        .lines
        .iter()
        .map(|(at, said)| (at, said.split_whitespace().collect::<Vec<_>>().join(" ")))
        .filter(|(_, said)| !said.is_empty())
        .map(|(at, said)| format!("({at}) {said}"))
        .collect();
    (!lines.is_empty()).then(|| {
        format!(
            "Title: {}\nURL: https://www.youtube.com/watch?v={}\n\n{}",
            found.title,
            found.video,
            lines.join("\n")
        )
    })
}

impl AppCoordinator {
    pub(crate) fn mine_copy_transcript(&self, tab: &TabId) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let window = listed.window_id.clone();
        if !ardia_ui::site::controls::is_youtube_video(&listed.url) {
            return self.mine_toast(window, "Open a YouTube video first", ICON);
        }
        let reply = self.evaluate_page_within(tab, asset!("transcript/read.js"), Duration::from_secs(20));
        let me = self.weak();
        self.spawn(async move {
            let found = reply.await.and_then(crate::mine_kit::posted::<Transcript>);
            let Some(me) = me.upgrade() else {
                return;
            };
            match found.as_ref().and_then(text) {
                Some(text) => {
                    me.effect(ShellEffect::Copy(text));
                    me.mine_toast(window, "Copied transcript", ICON);
                }
                None => me.mine_toast(window, "This video has no transcript", ICON),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_the_transcript_script_is_never_refused() {
        assert!(crate::page_script::posts_its_result(asset!("transcript/read.js")));
        assert!(crate::page_script::posts_only_strings(asset!("transcript/read.js")));
    }

    #[test]
    fn mine_a_transcript_copies_as_title_link_and_timed_lines() {
        let read = |lines: &[(&str, &str)]| Transcript {
            title: "A talk".into(),
            video: "abc".into(),
            lines: lines.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect(),
        };
        assert_eq!(
            text(&read(&[("0:01", "hello\n  there"), ("0:02", "\n"), ("1:02:03", "bye")])).as_deref(),
            Some("Title: A talk\nURL: https://www.youtube.com/watch?v=abc\n\n(0:01) hello there\n(1:02:03) bye")
        );
        assert!(text(&read(&[("0:02", " \n")])).is_none());
        assert!(text(&read(&[])).is_none());
    }
}
