use std::sync::Arc;

use ardia_engine::Services;
use serde_json::Value;

use crate::coordinator::AppCoordinator;

pub(crate) struct SiteChange(std::sync::Weak<AppCoordinator>);

impl Drop for SiteChange {
    fn drop(&mut self) {
        if let Some(me) = self.0.upgrade() {
            me.invalidate_autoplay();
        }
    }
}

impl SiteChange {
    pub(crate) async fn clear_icons(
        self,
        mut cleared: ardia_engine::EngineResult<Value>,
    ) -> ardia_engine::EngineResult<Value> {
        if !AppCoordinator::unlisted_icons_cleared(self.0.clone()).await
            && let Some(told) = cleared.as_mut().ok().and_then(Value::as_object_mut)
        {
            told.insert("storage".into(), false.into());
        }
        cleared
    }
}

impl AppCoordinator {
    pub(crate) fn begin_site_change(&self) -> SiteChange {
        self.invalidate_autoplay();
        SiteChange(self.weak())
    }

    pub(crate) fn write_site_setting(
        &self,
        services: Services<'_, dyn ardia_engine::BrowserEngine>,
        store: &str,
        origin: &str,
        setting: Option<(&str, &str)>,
    ) -> impl Future<Output = ardia_engine::EngineResult<Value>> + use<> {
        let change = self.begin_site_change();
        let before = self.kept_site_rules(store, origin);
        let (me, store_name, site) = (self.weak(), store.to_owned(), origin.to_owned());
        let wrote = setting.map(|(kind, value)| (kind.to_owned(), value.to_owned()));
        let reply = (self.note_site_rule(store, origin, setting)).then(|| match setting {
            Some((kind, value)) => services.sites().set_setting(origin, kind, value),
            None => services.sites().reset(origin),
        });
        async move {
            let result = match reply {
                Some(reply) => reply.await,
                None => Ok(serde_json::json!({ "ok": true })),
            };
            // A value the engine refuses never becomes the space's rule.
            if let (Err(_), Some(me), Some(before)) = (&result, me.upgrade(), before) {
                me.put_back_site_rules(&store_name, &site, before, wrote);
            }
            drop(change);
            result
        }
    }

    pub(crate) async fn clear_site_of(
        &self,
        engine: Arc<dyn ardia_engine::BrowserEngine>,
        profile: &ardia_state::ProfileId,
        container: Option<&str>,
        dir: String,
        carry_profile: String,
        origin: &str,
    ) -> Option<Value> {
        let cleared = match container {
            Some(container) => {
                let engine_profile = self.engine_profile(profile)?;
                let change = self.begin_site_change();
                let cleared = engine
                    .clear_container(
                        engine_profile,
                        container,
                        &[
                            ardia_engine::BrowsingDataKind::SiteData,
                            ardia_engine::BrowsingDataKind::Cache,
                        ],
                        None,
                        Some(origin),
                    )
                    .await
                    .map(|()| serde_json::json!({ "storage": true }));
                change.clear_icons(cleared).await
            }
            None => self
                .clear_one_site(
                    engine,
                    dir,
                    carry_profile,
                    origin.to_owned(),
                    crate::webkit::site_data::SiteReach::OwnStorage,
                )
                .await
                .unwrap_or_else(|_| {
                    Err(ardia_engine::EngineError::failed(
                        "the site data clear didn't finish",
                    ))
                }),
        };
        cleared
            .map_err(|problem| log::warn!("site data for {origin} wasn't cleared: {problem}"))
            .ok()
    }
}
