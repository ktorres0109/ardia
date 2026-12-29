//! mine: one quiet button beside the wand that offers what this page can use.

use gpui::{AnyElement, IntoElement, MouseButton, ParentElement, div, prelude::*};

use crate::msg::Msg;
use crate::primitives::controls::IconButton;
use crate::primitives::icons::Icon;
use crate::window::chrome::Chrome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suggestion {
    Video,
    Sound,
    Reader,
}

fn pick(audible: bool, video: bool, article: bool) -> Option<Suggestion> {
    if audible && video {
        Some(Suggestion::Video)
    } else if audible {
        Some(Suggestion::Sound)
    } else {
        article.then_some(Suggestion::Reader)
    }
}

pub fn button(c: &Chrome) -> Option<AnyElement> {
    let tab = c.active?;
    crate::site::model::site_origin(&tab.url)?;
    let video = c.host.media_pip_open(&tab.id)
        || c.host
            .media_session(&tab.id)
            .is_some_and(|session| session.now.has_video);
    let reader = c.host.reader_status(&tab.id);
    let suggestion = pick(tab.live.audible, video, reader.available || reader.active)?;
    if c.host.suggestion_hidden(&tab.id) {
        return None;
    }
    let (icon, title, msg) = match suggestion {
        Suggestion::Video => (
            Icon::Sparkles,
            "Video",
            Msg::TogglePopover(ardia_state::windows::Popover::Custom(
                crate::site::render::VIDEO_POPOVER.to_owned(),
            )),
        ),
        Suggestion::Sound => (Icon::Sliders, "Sound", Msg::command("soundEq")),
        Suggestion::Reader => (Icon::Doc, "Reader", Msg::command("toggleReader")),
    };
    let p = c.p;
    let emit = c.emit.clone();
    let host = std::sync::Arc::clone(c.host);
    let id = tab.id.clone();
    let button = div()
            .flex_none()
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                cx.stop_propagation();
                host.flip_site_toggle(id.clone(), "suggest");
                window.refresh();
            })
            .child(
                IconButton::new("mine-suggestion", icon, p)
                    .size(ardia_theme::tokens::icon_button::TOOLBAR)
                    .selector("mine-suggestion")
                    .label(title)
                    .shrinks_on_press()
                    .color(p.downloads_tint)
                    .tooltip(format!("{title} · right-click to hide on this site"), p)
                    .on_click(move |_, window, cx| emit.send(msg.clone(), window, cx)),
            )
            .into_any_element();
    if crate::sidebar::motion_clock::still() {
        return Some(button);
    }
    Some(crate::primitives::appear::rise(
        "mine-suggestion-rise",
        button,
        crate::primitives::appear::Rise::lift(true),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_one_suggestion_at_a_time_video_then_sound_then_reader() {
        assert_eq!(pick(true, true, true), Some(Suggestion::Video));
        assert_eq!(pick(true, false, true), Some(Suggestion::Sound));
        assert_eq!(pick(false, true, true), Some(Suggestion::Reader), "a silent video is not offered");
        assert_eq!(pick(false, true, false), None);
    }
}
