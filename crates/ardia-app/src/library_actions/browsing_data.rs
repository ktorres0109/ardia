use ardia_engine::{BrowsingDataKind, Services};
use ardia_state::ProfileId;
use ardia_state::actions::Action;
use ardia_ui::ClearBrowsingData;
use futures::channel::oneshot;

use crate::coordinator::AppCoordinator;

pub fn browsing_data_kinds(request: &ClearBrowsingData) -> Vec<BrowsingDataKind> {
    let mut kinds = Vec::new();
    if request.history {
        kinds.push(BrowsingDataKind::History);
    }
    if request.site_data {
        kinds.push(BrowsingDataKind::SiteData);
        kinds.push(BrowsingDataKind::Cache);
    }
    kinds
}

impl AppCoordinator {
    /// mine: a cleared space's pages leave the shared engine's list too: all of that time but what another space lists.
    async fn forget_pages_in_shared_engine(
        &self,
        profile: &ProfileId,
        since: Option<i64>,
        until: i64,
    ) -> bool {
        let Some((engine, dir)) = self.engine().zip(self.service_profile_dir(profile)) else {
            return false;
        };
        let listed = Services::new(engine.as_ref(), &dir)
            .history()
            .query_raw(ardia_state::history::MAX_ENTRIES as u32, 1);
        let engine_pages = (listed.await)
            .and_then(|raw| crate::history_sync::decode_history(&String::from_utf8_lossy(&raw)));
        let engine_pages = match engine_pages {
            Ok(pages) => pages,
            Err(problem) => {
                log::warn!("the engine's history wasn't read, so nothing was cleared: {problem}");
                return false;
            }
        };
        let gone: Vec<String> = {
            let state = self.store().snapshot();
            let own = state.webkit_store(profile);
            let others: Vec<_> = (state.history.iter())
                .filter(|(store, _)| **store != own)
                .map(|(_, history)| history)
                .collect();
            let cleared = |page: &ardia_state::history::HistoryEntry| {
                page.last_visit >= since.unwrap_or(i64::MIN)
                    && page.last_visit <= until
                    && others.iter().all(|history| history.get(&page.url).is_none())
            };
            let own_pages = state.history_of(profile).into_iter().flat_map(|h| h.entries());
            let mut gone: Vec<_> = (own_pages.chain(&engine_pages))
                .filter(|page| cleared(page))
                .map(|page| page.url.clone())
                .collect();
            gone.sort_unstable();
            gone.dedup();
            gone
        };
        if gone.is_empty() {
            return true;
        }
        let deleted = Services::new(engine.as_ref(), &dir).history().delete_urls(&gone);
        (deleted.await)
            .inspect_err(|problem| log::warn!("cleared pages are still in the engine: {problem}"))
            .is_ok()
    }

    pub(crate) fn forget_history_in_engine(&self, profile: &ProfileId, urls: &[String]) {
        if urls.is_empty() || profile.is_incognito() {
            return;
        }
        let target = self.engine().zip(self.service_profile_dir(profile));
        let reply = target.map(|(engine, profile_dir)| {
            Services::new(engine.as_ref(), &profile_dir)
                .history()
                .delete_urls(urls)
        });
        let me = self.weak();
        self.spawn_under(crate::counted::token(), async move {
            if let Some(reply) = reply
                && let Err(problem) = reply.await
            {
                log::warn!("history pages weren't removed from the engine: {problem}");
            }
            if let Some(me) = me.upgrade() {
                me.post_effect_under(crate::counted::token(), |after_delete| {
                    drop(after_delete.clear_unlisted_icons());
                });
            }
        });
    }

    pub fn clear_container_data_for(
        &self,
        profile: ProfileId,
        container: ardia_state::ContainerId,
    ) -> oneshot::Receiver<bool> {
        let state = self.store().snapshot();
        let owned = state
            .profiles
            .get(&profile)
            .is_some_and(|owner| owner.container(&container).is_some());
        let (answer, reply) = oneshot::channel();
        if !owned {
            let _ = answer.send(false);
            return reply;
        }
        let cleared = self.container_work(
            crate::idle_profiles::ContainerWork::Clear,
            crate::reconcile::canonical_profile_folder(&state, &profile),
            self.engine_profile(&profile),
            container,
        );
        let me = self.weak();
        self.spawn(async move {
            let data_cleared = matches!(cleared.await, Ok(Ok(())));
            let icons_cleared = Self::unlisted_icons_cleared(me).await;
            let _ = answer.send(data_cleared && icons_cleared);
        });
        reply
    }

    pub fn clear_browsing_data_for(
        &self,
        profile: ProfileId,
        request: ClearBrowsingData,
    ) -> oneshot::Receiver<bool> {
        let (answer, reply) = oneshot::channel();
        let kinds = browsing_data_kinds(&request);
        if kinds.is_empty() {
            let _ = answer.send(false);
            return reply;
        }
        let engine_side = (!profile.is_incognito())
            .then(|| self.engine().zip(self.engine_profile(&profile)))
            .flatten();
        if engine_side.is_none() && !profile.is_incognito() {
            let _ = answer.send(false);
            return reply;
        }
        let state = self.store().snapshot();
        let carry_profile = state.webkit_store(&profile);
        let containers = state.containers_of_store(&carry_profile);
        let shares = containers.is_some() && !profile.is_incognito();
        if request.history && !profile.is_incognito() && self.own_history_pending(&carry_profile) {
            let _ = answer.send(false);
            return reply;
        }
        // shortcut: this engine can only clear an engine profile together with every container in it, so Personal's
        // site data can't be cleared at once while spaces share it. Lift when the engine takes a list of containers.
        if request.site_data
            && containers.is_some()
            && state.own_container_of_store(&carry_profile).is_none()
        {
            if let Some(window) = state.window_order.first() {
                self.mine_toast(
                    window.clone(),
                    "Nothing cleared: it would sign your other spaces out too. Clear sites one by one instead",
                    "exclamationmark.triangle",
                );
            }
            let _ = answer.send(false);
            return reply;
        }
        let change = self.begin_site_change();
        let holds_carries = request.site_data || request.history;
        let carries_settled =
            holds_carries.then(|| crate::webkit::site_data::begin_site_data_clear(&carry_profile));
        let data_dir = self.config().data_dir.clone();
        struct BrowsingClearGuard {
            data_dir: Option<std::path::PathBuf>,
            profile: Option<String>,
            site_data: bool,
            history: bool,
        }
        impl BrowsingClearGuard {
            fn finish(&mut self, site_data: bool, history: bool) {
                if let Some(profile) = self.profile.take() {
                    crate::webkit::site_data::end_site_data_clear(
                        self.data_dir.as_deref(),
                        &profile,
                        site_data,
                        history,
                    );
                }
            }
        }
        impl Drop for BrowsingClearGuard {
            fn drop(&mut self) {
                self.finish(self.site_data, self.history);
            }
        }
        let mut clear_guard = holds_carries.then(|| BrowsingClearGuard {
            data_dir: data_dir.clone(),
            profile: Some(carry_profile.clone()),
            site_data: false,
            history: false,
        });
        let since = request.since.map(|ms| ms as f64);
        let me = self.weak();
        let consent = crate::counted::token();
        let webkit_profile = self.offers_webkit().then(|| carry_profile.clone());
        self.spawn_under(consent.clone(), async move {
            let _change = change;
            let carries_drained = match carries_settled {
                Some(settled) => settled.await,
                None => true,
            };
            let mut container_cleared: Option<Vec<_>> = None;
            let cleared = engine_side.and_then(|(engine, engine_profile)| {
                let Some(containers) = containers else {
                    return Some(engine.clear_browsing_data(engine_profile, &kinds, since));
                };
                // The engine's history is every space's, so only this space's pages go (below).
                let (_, own): (Vec<_>, Vec<_>) = kinds
                    .into_iter()
                    .partition(|kind| *kind == BrowsingDataKind::History);
                container_cleared = (!own.is_empty()).then(|| {
                    let clear = |id: &ardia_state::ContainerId| {
                        engine.clear_container(engine_profile, id.as_str(), &own, since, None)
                    };
                    containers.iter().map(clear).collect()
                });
                None
            });
            let mut webkit_cleared = true;
            if let Some(webkit_profile) = webkit_profile {
                let (finished, cleared_webkit) = oneshot::channel();
                crate::webkit::page::clear_browsing_data(
                    &webkit_profile,
                    request.history,
                    request.site_data,
                    request.site_data,
                    request.since.map(|ms| ms as f64),
                    Box::new(move |ok| {
                        let _ = finished.send(ok);
                    }),
                );
                webkit_cleared = cleared_webkit.await.unwrap_or(false);
            }
            let held_back = !carries_drained || !webkit_cleared;
            if held_back {
                ardia_telemetry::counts::add_for(
                    consent.as_ref(),
                    if carries_drained {
                        "browsing_data_clear_webkit_failures"
                    } else {
                        "browsing_data_clear_carry_timeouts"
                    },
                    1,
                );
            }
            let engine_cleared = match cleared {
                Some(cleared) => Some(
                    cleared
                        .await
                        .inspect_err(|problem| {
                            log::warn!("browsing data wasn't cleared: {problem}")
                        })
                        .is_ok(),
                ),
                None => None,
            };
            let engine_cleared = match container_cleared {
                Some(own) => {
                    let own = futures::future::join_all(own).await;
                    Some(own.iter().all(Result::is_ok) && engine_cleared != Some(false))
                }
                None => engine_cleared,
            };
            if let Some(guard) = clear_guard.as_mut() {
                guard.finish(request.site_data, request.history);
            }
            if request.history
                && engine_cleared != Some(false)
                && let Some(me) = me.upgrade()
            {
                let (since, until) = (request.since, request.started_at);
                if shares && !me.forget_pages_in_shared_engine(&profile, since, until).await {
                    let _ = answer.send(false);
                    return;
                }
                me.dispatch_quietly(Action::ClearHistory {
                    profile,
                    since,
                    until,
                });
                me.save_own_history(false);
            }
            let icons_cleared = match me.upgrade().map(|me| me.clear_stored_icons()) {
                Some(cleared) => cleared.await.unwrap_or(false),
                None => false,
            };
            let complete = engine_cleared != Some(false) && !held_back && icons_cleared;
            if engine_cleared.is_some() {
                ardia_telemetry::counts::add_for(
                    consent.as_ref(),
                    if complete {
                        "browsing_data_clears"
                    } else {
                        "browsing_data_clear_failures"
                    },
                    1,
                );
            }
            let _ = answer.send(complete);
        });
        reply
    }
}
