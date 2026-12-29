use std::time::Duration;

use super::support::Browser;
use ardia_state::Action;
use ardia_state::windows::Popover;
use gpui::{TestAppContext, VisualTestContext, point, px};

#[gpui::test]
fn mine_a_press_just_under_the_look_panel_closes_it(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://example.com/");
    let shown = |browser: &Browser| {
        let state = browser.state();
        state.window(browser.window.as_str()).unwrap().chrome.popover.clone()
    };
    for (across, under) in [(20.0, 22.0), (130.0, 22.0), (130.0, 4.0)] {
        browser.act(
            cx,
            Action::SetPopover {
                window: browser.window.clone(),
                popover: Some(Popover::Custom(crate::site::render::LOOK_POPOVER.to_owned())),
            },
        );
        browser.redraw(cx);
        let panel = browser.drawn(cx, "mine-look");
        let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
        visual.simulate_click(
            point(panel.left() + px(across), panel.bottom() + px(under)),
            gpui::Modifiers::none(),
        );
        visual.run_until_parked();
        browser.redraw(cx);
        assert_eq!(shown(&browser), None, "{across} across, {under} under");
    }
}

#[gpui::test]
fn mine_mail_that_arrives_replaces_loading_under_a_resting_pointer(cx: &mut TestAppContext) {
    use ardia_state::model::TabPin;
    for pin in [TabPin::TILE, TabPin::Row] {
        let browser = Browser::open(cx);
        let mail = browser.new_tab(cx, "https://mail.google.com/mail/u/0/");
        browser.new_tab(cx, "https://example.com/");
        browser.set_pin(cx, &mail, Some(pin.clone()));
        browser.settle_rows(cx);
        let kind = if pin == TabPin::TILE { "tile" } else { "tab-row" };
        let selector: &'static str = Box::leak(format!("{kind}:{}", mail.as_str()).into_boxed_str());
        let row = browser.drawn(cx, selector);
        let mut visual = browser.visual(cx);
        visual.simulate_mouse_move(row.center(), None, gpui::Modifiers::none());
        visual.run_until_parked();
        visual.simulate_mouse_move(row.center() + point(px(2.0), px(0.0)), None, gpui::Modifiers::none());
        for _ in 0..200 {
            visual.executor().advance_clock(Duration::from_millis(10));
            visual.run_until_parked();
        }
        assert!(visual.debug_bounds("tab-hover-card").is_some(), "{kind} shows its card");
        assert!(visual.debug_bounds("mine-mail-row").is_none(), "{kind} is loading");
        browser.host.stage(|staged| {
            staged.previews.insert(
                mail.clone(),
                crate::host::MinePreview::Mail {
                    unread: 1,
                    rows: vec![("Sender".to_owned(), "Subject".to_owned())],
                },
            );
        });
        visual.run_until_parked();
        assert!(visual.debug_bounds("mine-mail-row").is_some(), "{kind} shows the mail");
    }
}

#[test]
fn mine_every_tool_has_its_own_icon() {
    assert_eq!(crate::sidebar::mine_panel::tools_without_an_icon(), []);
}

#[gpui::test]
fn mine_a_tool_with_nothing_to_do_says_so(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://example.com/");
    for (command, said) in [
        ("cleanUpTabs", "No old tabs to clean up"),
        ("closeDuplicateTabs", "No duplicate tabs"),
        ("allowCopyPaste", "This page can't use that"),
    ] {
        crate::tests::a11y_scenes::send(&browser, cx, crate::msg::Msg::command(command));
        let state = browser.state();
        let toasts = &state.window(browser.window.as_str()).unwrap().chrome.toasts;
        assert!(toasts.iter().any(|toast| toast.message == said), "{command}");
    }
}

#[gpui::test]
fn mine_colors_and_fonts_opens_where_the_wand_is(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://example.com/");
    browser.redraw(cx);
    crate::tests::a11y_scenes::send(&browser, cx, crate::msg::Msg::command("boostThisSite:look"));
    browser.redraw(cx);
    let state = browser.state();
    assert_eq!(
        state.window(browser.window.as_str()).unwrap().chrome.popover,
        Some(Popover::Custom(crate::boosts::BOOSTS_FROM_LOOK.to_owned()))
    );
}
