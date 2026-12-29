pub use ardia_webkit::site_settings::*;
use serde_json::Value;

impl crate::coordinator::AppCoordinator {
    pub(crate) fn load_webkit_policies(&self) {
        let Some(engine) = self.engine() else {
            return;
        };
        let state = self.store().snapshot();
        for profile in state.profiles.values() {
            let Some(dir) = self.service_profile_dir(&profile.id) else {
                continue;
            };
            let name = profile.webkit_store();
            let services = ardia_engine::Services::new(engine.as_ref(), &dir);
            let listing = self.site_rule_origins(services, &name);
            let (engine, me) = (engine.clone(), self.weak());
            self.spawn(async move {
                let Ok(value) = listing.await else {
                    return;
                };
                for origin in origins_from(&value) {
                    let Some(me) = me.upgrade() else {
                        return;
                    };
                    let services = ardia_engine::Services::new(engine.as_ref(), &dir);
                    let reply = me.site_rules(services, &name, &origin);
                    drop(me);
                    if let Ok(rules) = reply.await {
                        remember_policy(&name, &origin, &rules);
                    }
                }
            });
        }
    }

    pub(crate) fn webkit_page_profile(&self, tab: &ardia_state::TabId) -> Option<(String, String)> {
        let state = self.store().snapshot();
        let listed = state.tab(tab.as_str())?;
        if ardia_state::engines::tab_engine(&state, tab.as_str())
            != ardia_state::model::PageEngine::Webkit
        {
            return None;
        }
        let origin = origin_of(&listed.url)?;
        Some((state.webkit_store(&listed.profile_id), origin))
    }

    pub(crate) fn remember_webkit_policy(&self, tab: &ardia_state::TabId, rules: &Value) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let Some(origin) = origin_of(&listed.url) else {
            return;
        };
        let profile = state.webkit_store(&listed.profile_id);
        if !is_private(&profile) {
            remember_policy(&profile, &origin, rules);
        }
    }

    pub(crate) fn webkit_private_site_settings(&self, tab: &ardia_state::TabId) -> Option<Value> {
        let (profile, origin) = self.webkit_page_profile(tab)?;
        is_private(&profile).then(|| private_settings(&profile, &origin))
    }

    pub(crate) fn set_webkit_private_site_setting(
        &self,
        tab: &ardia_state::TabId,
        kind: &str,
        value: &str,
    ) -> bool {
        let Some((profile, origin)) = self.webkit_page_profile(tab) else {
            return false;
        };
        if !is_private(&profile) {
            return false;
        }
        self.invalidate_autoplay();
        set_private_choice(&profile, &origin, kind, value);
        true
    }
}
