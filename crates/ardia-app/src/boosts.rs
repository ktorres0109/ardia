// mine: the app puts boosts on pages itself, because the prebuilt engine has no boost code.
mod font_download;
mod fonts;

use std::sync::Arc;

use ardia_engine::EngineEvent;
use ardia_state::boosts::{Boost, BoostColors, Boosts, boosts_for_host, compile_with_fonts};
use ardia_state::{BrowserState, TabId};

use crate::coordinator::AppCoordinator;

#[derive(Default)]
pub struct BoostPushes {
    seen: Option<Arc<Boosts>>,
    fonts: fonts::GoogleFonts,
}

impl BoostPushes {
    fn fonts(&self) -> fonts::GoogleFonts {
        self.fonts.clone()
    }

    fn forget_current(&mut self) {
        self.seen = None;
    }
}

#[derive(Default)]
struct Look {
    css: String,
    js: String,
    zoom: u32,
    colors: Option<BoostColors>,
}

/// Puts the look on the page, or takes off what an earlier one left.
fn look_script(look: &Look) -> String {
    let css = serde_json::Value::from(look.css.as_str());
    let zoom = match look.zoom {
        0 | 100 => String::new(),
        size => (f64::from(size) / 100.0).to_string(),
    };
    let (filter, tint, opacity) = look.colors.map_or_else(Default::default, |c| {
        let flip = if c.invert { "invert(1) hue-rotate(180deg) " } else { "" };
        (
            format!(
                "{flip}saturate({:.2}) contrast({:.2}) brightness({:.2})",
                2.0 * c.original_saturation,
                0.5 + c.contrast,
                1.0 + 0.2 * c.brightness,
            ),
            format!("hsl({:.0} {:.0}% 50%)", c.hue, 100.0 * c.saturation),
            format!("{:.2}", 1.0 - c.original_saturation),
        )
    });
    format!(
        r#"(() => {{
  const root = document.documentElement;
  if (!root) return;
  const css = {css}, zoom = "{zoom}", filter = "{filter}";
  let style = document.getElementById("ardia-boost");
  if (!css) style?.remove();
  else {{
    if (!style) {{
      style = document.createElement("style");
      style.id = "ardia-boost";
      (document.head || root).append(style);
    }}
    if (style.textContent !== css) style.textContent = css;
  }}
  if (zoom) {{ root.style.zoom = zoom; root.dataset.ardiaBoostZoom = "1"; }}
  else if (root.dataset.ardiaBoostZoom) {{ root.style.zoom = ""; delete root.dataset.ardiaBoostZoom; }}
  let shade = document.getElementById("ardia-boost-shade");
  if (!filter) return void shade?.remove();
  if (!shade) {{
    shade = document.createElement("div");
    shade.id = "ardia-boost-shade";
    shade.append(document.createElement("div"));
    root.append(shade);
  }}
  shade.style.cssText = "position:fixed;inset:0;pointer-events:none;z-index:2147483646;backdrop-filter:" + filter;
  shade.firstChild.style.cssText = "position:absolute;inset:0;mix-blend-mode:color;background:{tint};opacity:{opacity}";
}})();"#
    )
}

/// The boost's own code, once for each page.
fn code_script(js: &str) -> String {
    format!("if (!window.ardiaBoostRan) {{ window.ardiaBoostRan = true;\n{js}\n}}")
}

impl AppCoordinator {
    fn mine_look(&self, boosts: &[&Boost]) -> Look {
        let fonts = self.google_fonts();
        let mut look = Look::default();
        for boost in boosts {
            self.fetch_missing_boost_fonts(boost.font.as_deref().into_iter());
            let compiled = compile_with_fonts(boost, &fonts);
            look.css.push_str(&compiled.css);
            look.css.push('\n');
            if !compiled.js.is_empty() {
                look.js.push_str(&compiled.js);
                look.js.push_str("\n;\n");
            }
            if compiled.zoom != 100 {
                look.zoom = compiled.zoom;
            }
            look.colors = boost.colors.or(look.colors);
        }
        look
    }

    fn mine_run_on(&self, tab: &TabId, scripts: Vec<String>) -> bool {
        let (Some(engine), Some(engine_tab)) = (self.engine(), self.engine_tab(tab)) else {
            return false;
        };
        self.spawn(async move {
            for script in scripts {
                crate::page_world::evaluate_in_world(engine.as_ref(), engine_tab, None, crate::reader::READER, &script).await;
            }
        });
        true
    }

    /// `also_remove` takes a boost that was turned off or deleted off an open page.
    fn mine_boost_tab(&self, state: &BrowserState, tab: &TabId, also_remove: bool) {
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        if listed.profile_id.is_incognito() {
            return;
        }
        let host = ardia_state::omnibox::url::host_of(&listed.url);
        let boosts = boosts_for_host(state.boosts_of(&listed.profile_id), &host);
        if boosts.is_empty() && !also_remove {
            return;
        }
        let look = self.mine_look(&boosts);
        let mut scripts = vec![look_script(&look)];
        if !look.js.is_empty() {
            scripts.push(code_script(&look.js));
        }
        self.mine_run_on(tab, scripts);
    }

    pub(crate) fn apply_boosts(&self, state: &BrowserState) {
        {
            let mut bridge = self.bridge.lock();
            let seen = &mut bridge.boost_pushes.seen;
            if seen.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, &state.boosts))
                || (seen.is_none() && state.boosts.is_empty())
            {
                return;
            }
            *seen = Some(Arc::clone(&state.boosts));
        }
        for tab in state.tabs.keys() {
            self.mine_boost_tab(state, tab, true);
        }
    }

    pub(crate) fn mine_boost_event(&self, event: &EngineEvent) {
        let engine_tab = match event {
            EngineEvent::UrlChanged { tab, .. } => tab,
            EngineEvent::LoadingChanged { tab, loading: false, .. } => tab,
            _ => return,
        };
        if let Some(tab) = self.state_tab(*engine_tab) {
            self.mine_boost_tab(&self.store.snapshot(), &tab, false);
        }
    }

    pub(crate) fn preview_boost_on(&self, tab: &TabId, boost: &Boost) -> bool {
        let shown = self.mine_run_on(tab, vec![look_script(&self.mine_look(&[boost]))]);
        if shown {
            ardia_telemetry::counts::count("boost_preview_used");
        }
        shown
    }

    pub(crate) fn clear_boost_preview_on(&self, tab: &TabId) {
        self.mine_boost_tab(&self.store.snapshot(), tab, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_a_boost_look_goes_on_and_comes_off() {
        let off = look_script(&Look::default());
        assert!(off.contains(r#"const css = "", zoom = "", filter = """#));
        let on = look_script(&Look {
            css: "p::after{content:\"</style>\"}".into(),
            zoom: 120,
            colors: Some(BoostColors { invert: true, ..BoostColors::default() }),
            ..Look::default()
        });
        assert!(on.contains(r#"zoom = "1.2""#));
        assert!(on.contains("invert(1) hue-rotate(180deg) saturate(1.00) contrast(1.00) brightness(1.00)"));
        assert!(on.contains("hsl(210 60% 50%)") && on.contains(r#"\"</style>\""#));
    }
}
