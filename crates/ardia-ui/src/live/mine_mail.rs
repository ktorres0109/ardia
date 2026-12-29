use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*};

use ardia_state::TabId;
use ardia_state::tabs::Tab;

use crate::host::MinePreview;
use crate::primitives::controls::PushButton;
use crate::primitives::tokens::radius;
use crate::primitives::tokens::space;
use crate::primitives::tokens::typography::TextRole;
use crate::scale::px;
use crate::window::chrome::Chrome;

pub fn mail_tab(tab: &Tab) -> bool {
    tab.pin.is_some() && tab.pin_home().starts_with("https://mail.google.com/")
}

pub(crate) fn shown_preview(c: &Chrome, tab: &TabId) -> Option<MinePreview> {
    crate::sidebar::hover_card::shown_tab(c.window.id.as_str())
        .filter(|shown| shown == tab)
        .and_then(|shown| c.state.tab(shown.as_str()))
        .filter(|tab| mail_tab(tab) && c.host.mine_preview_on("gmail"))
        .map(|tab| c.host.mine_preview(&tab.id))
}

pub fn mail_card(c: &Chrome, tab: &Tab) -> Option<AnyElement> {
    if !mail_tab(tab) || !c.host.mine_preview_on("gmail") {
        return None;
    }
    let preview = c.host.mine_preview(&tab.id);
    let p = c.p;
    let note = |text: &'static str| {
        TextRole::Caption
            .apply(div())
            .text_color(p.text_secondary)
            .child(text)
            .into_any_element()
    };
    let title = match &preview {
        MinePreview::Mail { unread, .. } => format!("{unread} unread"),
        _ => "Gmail".to_owned(),
    };
    let body: Vec<AnyElement> = match preview {
        MinePreview::Loading => vec![note("Loading…")],
        MinePreview::Asleep => vec![note("Open Gmail once to see new mail here.")],
        MinePreview::SignedOut => vec![note("Signed out. Open Gmail to sign in.")],
        MinePreview::Failed => {
            let host = c.host.clone();
            let id = tab.id.clone();
            vec![
                note("Couldn\u{2019}t read your mail."),
                PushButton::new("mine-mail-retry", "Try Again", p)
                    .on_click(move |_, _, _| host.mine_retry_preview(id.clone()))
                    .into_any_element(),
            ]
        }
        MinePreview::Mail { rows, .. } if rows.is_empty() => vec![note("No unread mail.")],
        MinePreview::Mail { rows, .. } => rows
            .into_iter()
            .map(|(from, subject)| {
                div()
                    .debug_selector(|| "mine-mail-row".into())
                    .flex()
                    .flex_col()
                    .child(
                        TextRole::CaptionStrong
                            .apply(div())
                            .truncate()
                            .child(SharedString::from(from)),
                    )
                    .child(
                        TextRole::Caption
                            .apply(div())
                            .truncate()
                            .text_color(p.text_secondary)
                            .child(SharedString::from(subject)),
                    )
                    .into_any_element()
            })
            .collect(),
    };
    Some(
        p.hover_panel("mine-mail-hover-card", radius::card())
            .w(px(crate::live::card::DOC_WIDTH))
            .child(
                div()
                    .p(px(space::L))
                    .flex()
                    .flex_col()
                    .gap(px(space::S))
                    .text_color(p.text)
                    .child(TextRole::CaptionStrong.apply(div()).child(title))
                    .children(body),
            )
            .into_any_element(),
    )
}
