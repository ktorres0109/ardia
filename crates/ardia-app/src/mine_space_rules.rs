//! mine: site permissions per space while spaces share one engine profile. The engine has one answer per site, so the
//! app keeps each space's own in `<data>/mine-site-rules.json` and gives the engine those of the space in front.
//!
//! shortcut: one site open in two spaces at once follows the space in front, and a site's background notifications
//! follow the space that showed it last. A rule set for a site no space shows reaches the engine with the first page, so
//! that page can start before it (only what Personal blocks is always there). Lift if the engine ever keeps settings per container.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use ardia_engine::{BrowserEngine, EngineResult, Services};
use ardia_state::ids::ProfileId;
use ardia_state::{BrowserState, TabId, WindowId};
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;

const FILE: &str = "mine-site-rules.json";
/// No site has this address, so the engine answers with its defaults.
const UNSET: &str = "https://nothing-set.invalid";

pub(crate) type Rules = BTreeMap<String, String>;
pub(crate) type Book = BTreeMap<String, BTreeMap<String, Rules>>;

/// An engine folder and a site in it.
type Site = (String, String);

/// What the engine should hold follows from the book and from who has a site; only what differs from `sent` is told.
#[derive(Default)]
pub(crate) struct Kept {
    book: Option<Book>,
    /// What the engine was last told; `None` where that isn't known.
    sent: HashMap<Site, BTreeMap<String, Option<String>>>,
    /// The space each site follows.
    shown: HashMap<Site, String>,
    /// The same for the kinds that reach a whole domain: a page on a subdomain has a say in these too.
    wide: HashMap<Site, String>,
    /// Who had each site when the engine was last told.
    told_for: HashMap<Site, [Option<String>; 2]>,
    changed: HashSet<Site>,
    /// The pages in front, and the engine folder of each once that is open.
    fronts: Vec<(String, String, Option<String>)>,
    deleted_looked_at: bool,
}

impl Kept {
    /// A page of the space is there. `free`: whether no other space's page in front needs that site's wide answers.
    fn claim(&mut self, dir: &str, store: &str, origin: &str, free: impl Fn(&str) -> bool) {
        let site = (dir.to_owned(), origin.to_owned());
        if self.shown.insert(site.clone(), store.to_owned()).is_none_or(|was| was != store) {
            self.changed.insert(site);
        }
        for origin in with_parents(origin).into_iter().filter(|origin| free(origin)) {
            let site = (dir.to_owned(), origin);
            if self.wide.insert(site.clone(), store.to_owned()).is_none_or(|was| was != store) {
                self.changed.insert(site);
            }
        }
    }

    fn has(&self, site: &Site, kind: &str) -> Option<&String> {
        if WIDE.contains(&kind) { self.wide.get(site) } else { self.shown.get(site) }
    }

    fn want(&self, site: &Site, kind: &str) -> String {
        let of = |store: &str| self.book.as_ref()?.get(store)?.get(&site.1)?.get(kind).cloned();
        let value = match self.has(site, kind) {
            Some(store) => of(store),
            // Nobody shows it, so it can only ask; but what Personal blocks stays blocked, and its sites may notify
            // with no page of theirs open.
            None => of("").filter(|value| value == "block" || kind == "notifications"),
        };
        value.unwrap_or_else(|| "default".to_owned())
    }

    /// What the engine has to be told now.
    fn due(&mut self) -> Vec<(Site, String, String)> {
        let mut due = Vec::new();
        for site in std::mem::take(&mut self.changed) {
            let now = [self.shown.get(&site).cloned(), self.wide.get(&site).cloned()];
            let was = self.told_for.insert(site.clone(), now.clone()).unwrap_or_default();
            // The engine doesn't say when it keeps an answer for one visit only, so the next space gets its whole set.
            for (kind, sent) in self.sent.get_mut(&site).into_iter().flatten() {
                let wide = usize::from(WIDE.contains(&kind.as_str()));
                if was[wide] != now[wide] {
                    *sent = None;
                }
            }
            let book = self.book.iter().flat_map(BTreeMap::values);
            let mut kinds: BTreeSet<String> =
                book.filter_map(|sites| sites.get(&site.1)).flat_map(|rules| rules.keys().cloned()).collect();
            kinds.extend(self.sent.get(&site).into_iter().flat_map(|sent| sent.keys().cloned()));
            for kind in kinds {
                let value = self.want(&site, &kind);
                let sent = self.sent.entry(site.clone()).or_default();
                if sent.insert(kind.clone(), Some(value.clone())).flatten().as_ref() != Some(&value) {
                    due.push((site.clone(), kind, value));
                }
            }
        }
        due
    }

    /// The space got an answer for one visit there, maybe in a frame of a page whose own site is another.
    fn visited(&mut self, site: &Site, store: &str) {
        let sent = self.sent.entry(site.clone()).or_default();
        for (_, kind) in KINDS {
            sent.entry(kind.to_owned()).or_insert_with(|| Some("default".to_owned()));
        }
        self.told_for.insert(site.clone(), [Some(store.to_owned()), Some(store.to_owned())]);
    }

    /// The engine may hold something else for this kind than it was told.
    fn unsure(&mut self, site: &Site, kind: &str) {
        self.sent.entry(site.clone()).or_default().insert(kind.to_owned(), None);
        self.changed.insert(site.clone());
    }

    fn answered(&mut self, (site, kind, value): (Site, String, String), took: bool, shared: bool) -> bool {
        let sent = self.sent.get(&site).and_then(|sent| sent.get(&kind));
        if sent != Some(&Some(value)) {
            return false;
        }
        if !took {
            self.unsure(&site, &kind);
            return false;
        }
        let Some(sites) = self.book.as_mut().and_then(|book| book.get_mut(DELETED)).filter(|_| shared) else {
            return false;
        };
        let gone = sites.get_mut(&site.1).is_some_and(|kinds| kinds.remove(&kind).is_some());
        sites.retain(|_, kinds| !kinds.is_empty());
        if sites.is_empty() {
            self.book.as_mut().map(|book| book.remove(DELETED));
        }
        gone
    }
}

/// The engine applies these to every subdomain.
const WIDE: [&str; 2] = ["cookies", "storageAccess"];

/// Answers of deleted spaces the engine may still hold.
const DELETED: &str = "@deleted";

/// The engine's own names in Preferences and the ones its site settings service uses.
const KINDS: [(&str, &str); 23] = [
    ("popups", "popups"),
    ("media_stream_camera", "camera"),
    ("media_stream_mic", "microphone"),
    ("geolocation", "location"),
    ("notifications", "notifications"),
    ("sound", "sound"),
    ("autoplay", "autoplay"),
    ("auto_picture_in_picture", "autoPictureInPicture"),
    ("javascript", "javascript"),
    ("images", "images"),
    ("clipboard", "clipboard"),
    ("automatic_downloads", "automaticDownloads"),
    ("cookies", "cookies"),
    ("midi_sysex", "midi"),
    ("sensors", "sensors"),
    ("window_placement", "windowManagement"),
    ("local_fonts", "localFonts"),
    ("idle_detection", "idleDetection"),
    ("file_system_write_guard", "fileSystem"),
    ("storage_access", "storageAccess"),
    ("keyboard_lock", "keyboardLock"),
    ("pointer_lock", "pointerLock"),
    ("camera_pan_tilt_zoom", "cameraPanTiltZoom"),
];

fn plain(origin: &str) -> String {
    let origin = origin.trim_end_matches('/');
    let port = if origin.starts_with("https:") { ":443" } else { ":80" };
    origin.strip_suffix(port).unwrap_or(origin).to_owned()
}

fn from_preferences(preferences: &Value) -> BTreeMap<String, Rules> {
    let mut found: BTreeMap<String, Rules> = BTreeMap::new();
    for (stored, kind) in KINDS {
        let rows = preferences.pointer(&format!("/profile/content_settings/exceptions/{stored}"));
        for (pattern, row) in rows.and_then(Value::as_object).into_iter().flatten() {
            let (site, under) = pattern.split_once(',').unwrap_or((pattern, "*"));
            if under != "*" && under != site {
                continue;
            }
            // The engine widens these two to the whole domain by itself.
            let site = match kind {
                "cookies" | "storageAccess" => site.replacen("://[*.]", "://", 1),
                _ => site.to_owned(),
            };
            let value = match row.get("setting").and_then(Value::as_i64) {
                Some(1) => "allow",
                Some(2) => "block",
                Some(3) => "ask",
                _ => continue,
            };
            if site.starts_with("http") && !site.contains('*') {
                (found.entry(plain(&site)).or_default()).insert(kind.into(), value.into());
            }
        }
    }
    found
}

pub(crate) fn read(data_dir: &Path) -> std::io::Result<Book> {
    match std::fs::read(data_dir.join(FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => Ok(Book::new()),
        Err(problem) => Err(problem),
    }
}

pub(crate) fn write(data_dir: &Path, book: &Book) -> std::io::Result<()> {
    crate::mine_kit::write_atomic(&data_dir.join(FILE), &serde_json::to_vec_pretty(book)?)
}

/// Takes over the answers the engine kept for a space until now.
pub(crate) fn take_over(data_dir: &Path, folder: &Path, store: &str) -> std::io::Result<()> {
    let preferences: Value = match std::fs::read(folder.join("Preferences")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(problem) => return Err(problem),
    };
    let mut book = read(data_dir)?;
    // Kept answers win: the engine's held whichever space was in front if spaces shared it before.
    (book.entry(store.to_owned())).or_insert_with(|| from_preferences(&preferences));
    write(data_dir, &book)
}

fn put_back(rules: &mut Rules, before: Rules, wrote: Option<(String, String)>) {
    let Some((kind, value)) = wrote else {
        for (kind, value) in before {
            rules.entry(kind).or_insert(value);
        }
        return;
    };
    let still = rules.get(&kind).map_or("default", String::as_str) == value;
    match before.get(&kind) {
        _ if !still => {}
        Some(old) => drop(rules.insert(kind, old.clone())),
        None => drop(rules.remove(&kind)),
    }
}

fn laid_over(mut defaults: Value, own: Option<&Rules>) -> Value {
    let rows = match defaults.get("settings").is_some_and(Value::is_object) {
        true => defaults.get_mut("settings"),
        false => Some(&mut defaults),
    };
    if let Some(rows) = rows.and_then(Value::as_object_mut) {
        for (kind, value) in own.into_iter().flatten() {
            rows.insert(kind.clone(), json!({ "value": value, "isDefault": false }));
        }
    }
    defaults
}

impl AppCoordinator {
    fn keeps_rules_for(&self, store: &str) -> bool {
        !store.contains('@') && self.own_library()
    }

    fn with_space_rules<T>(&self, run: impl FnOnce(&mut Kept) -> T) -> T {
        let data_dir = self.config().data_dir.clone();
        let mut bridge = self.bridge.lock();
        let kept = &mut bridge.mine_rules;
        kept.book.get_or_insert_with(|| {
            data_dir.map_or_else(Book::new, |dir| {
                read(&dir).unwrap_or_else(|problem| {
                    log::error!("the spaces' site permissions weren't read: {problem}");
                    let _ = std::fs::rename(dir.join(FILE), dir.join(format!("{FILE}.unreadable")));
                    Book::new()
                })
            })
        });
        run(kept)
    }

    /// Forgets a deleted space's answers. The engine is told once it is there, which can be after the next launch.
    pub(crate) fn forget_site_rules_of(&self, store: &str) {
        let book = self.with_space_rules(|kept| {
            let book = kept.book.get_or_insert_default();
            let gone = book.remove(store).unwrap_or_default();
            if !gone.is_empty() {
                let deleted = book.entry(DELETED.to_owned()).or_default();
                for (origin, rules) in gone {
                    let kinds = rules.into_keys().map(|kind| (kind, "default".to_owned()));
                    deleted.entry(origin).or_default().extend(kinds);
                }
            }
            kept.deleted_looked_at = false;
            let book = book.clone();
            for holds in [&mut kept.shown, &mut kept.wide] {
                holds.retain(|site, now| {
                    if now == store {
                        kept.changed.insert(site.clone());
                    }
                    now != store
                });
            }
            book
        });
        self.save_rules(&book);
        self.look_at_deleted_rules();
        // The sites it had, where nothing of it was noted.
        self.settle_rules();
    }

    fn look_at_deleted_rules(&self) {
        // Every wake of the app comes by here.
        if self.with_space_rules(|kept| kept.deleted_looked_at) {
            return;
        }
        let dir = self.shared_rules_dir();
        self.with_space_rules(|kept| {
            let deleted = kept.book.as_ref().and_then(|book| book.get(DELETED)).cloned();
            kept.deleted_looked_at = deleted.is_none() || dir.is_some();
            for (dir, (origin, kinds)) in dir.iter().flat_map(|dir| deleted.iter().flatten().map(move |row| (dir, row))) {
                for kind in kinds.keys() {
                    kept.unsure(&(dir.clone(), origin.clone()), kind);
                }
            }
        });
        if dir.is_some() {
            self.settle_rules();
        }
    }

    /// The folder spaces share, found through any space that has it open: Personal itself may not be.
    fn shared_rules_dir(&self) -> Option<String> {
        let state = self.store().snapshot();
        let shared = state.engine_profile(&ProfileId::from(ardia_state::ids::DEFAULT_PROFILE_ID));
        let mut sharing = state.profiles.keys().filter(|id| state.engine_profile(id) == shared);
        sharing.find_map(|id| self.service_profile_dir(id))
    }

    /// Tells the engine what it should hold and doesn't. Nothing is started when there is nothing to tell.
    fn settle_rules(&self) {
        let Some(engine) = self.engine() else {
            return;
        };
        let due = self.with_space_rules(Kept::due);
        if due.is_empty() {
            return;
        }
        let shared = self.shared_rules_dir();
        let replies: Vec<_> = (due.iter())
            .map(|((dir, origin), kind, value)| {
                Services::new(engine.as_ref(), dir).sites().set_setting(origin, kind, value)
            })
            .collect();
        self.invalidate_autoplay();
        let me = self.weak();
        self.spawn(async move {
            let replies = futures::future::join_all(replies).await;
            if let Some(problem) = replies.iter().find_map(|reply| reply.as_ref().err()) {
                log::warn!("a space's site permission didn't reach the engine: {problem}");
            }
            let Some(me) = me.upgrade() else {
                return;
            };
            // A refused one is tried again when a page or window next changes, not at once: that could go on forever.
            let book = me.with_space_rules(|kept| {
                let mut gone = false;
                for (told, reply) in due.into_iter().zip(replies) {
                    let in_shared = shared.as_ref() == Some(&told.0.0);
                    gone |= kept.answered(told, reply.is_ok(), in_shared);
                }
                kept.book.clone().filter(|_| gone)
            });
            if let Some(book) = book {
                me.save_rules(&book);
            }
        });
    }

    fn save_rules(&self, book: &Book) {
        if let Some(dir) = &self.config().data_dir
            && let Err(problem) = write(dir, book)
        {
            log::error!("a site permission wasn't saved: {problem}");
        }
    }

    pub(crate) fn kept_site_rules(&self, store: &str, origin: &str) -> Option<Rules> {
        self.keeps_rules_for(store).then(|| {
            let own = |kept: &mut Kept| kept.book.as_ref()?.get(store)?.get(&plain(origin)).cloned();
            self.with_space_rules(own).unwrap_or_default()
        })
    }

    /// Undoes one refused write, and nothing that was chosen since.
    pub(crate) fn put_back_site_rules(
        &self,
        store: &str,
        origin: &str,
        before: Rules,
        wrote: Option<(String, String)>,
    ) {
        let kind = wrote.as_ref().map(|(kind, _)| kind.clone());
        self.edit_rules(store, origin, |rules| put_back(rules, before, wrote));
        if let Some(dir) = self.webkit_engine_profile_dir(store) {
            self.with_space_rules(|kept| {
                let site = (dir, plain(origin));
                let known = kept.sent.get(&site).into_iter().flat_map(|sent| sent.keys().cloned());
                let kinds: Vec<String> = known.filter(|known| kind.as_ref().is_none_or(|kind| kind == known)).collect();
                kinds.iter().for_each(|kind| kept.unsure(&site, kind));
            });
        }
        self.settle_rules();
    }

    fn edit_rules(&self, store: &str, origin: &str, edit: impl FnOnce(&mut Rules)) {
        let dir = self.webkit_engine_profile_dir(store);
        let book = self.with_space_rules(|kept| {
            let book = kept.book.get_or_insert_default();
            let sites = book.entry(store.to_owned()).or_default();
            let rules = sites.entry(plain(origin)).or_default();
            let before = rules.clone();
            edit(rules);
            let removed: Vec<String> = before.into_keys().filter(|kind| !rules.contains_key(kind)).collect();
            sites.retain(|_, rules| !rules.is_empty());
            let book = book.clone();
            if let Some(dir) = dir {
                let site = (dir, plain(origin));
                let sent = kept.sent.entry(site.clone()).or_default();
                removed.into_iter().for_each(|kind| drop(sent.entry(kind).or_insert(None)));
                kept.changed.insert(site);
            }
            book
        });
        self.save_rules(&book);
    }

    /// Notes a space's own answer. True: the space has the site, so the caller tells the engine and hears if it refuses.
    pub(crate) fn note_site_rule(&self, store: &str, origin: &str, rule: Option<(&str, &str)>) -> bool {
        if !self.keeps_rules_for(store) {
            return true;
        }
        self.edit_rules(store, origin, |rules| match rule {
            None => rules.clear(),
            Some((kind, "default")) => drop(rules.remove(kind)),
            Some((kind, value)) => drop(rules.insert(kind.to_owned(), value.to_owned())),
        });
        let Some(dir) = self.webkit_engine_profile_dir(store) else {
            return false;
        };
        // The engine turns down what it doesn't know, which undoes it here too.
        let known = |(kind, value)| {
            KINDS.iter().any(|(_, known)| *known == kind) && ["allow", "block", "ask", "default"].contains(&value)
        };
        if !rule.is_none_or(known) {
            return true;
        }
        let alone = self.shared_rules_dir().as_ref() != Some(&dir);
        let ours = self.with_space_rules(|kept| {
            if alone {
                kept.claim(&dir, store, &plain(origin), |_| true);
            }
            let site = (dir, plain(origin));
            let ours = match rule {
                // Reset one by one, so that what another space holds there stays.
                None => {
                    for (_, kind) in KINDS {
                        if kept.has(&site, kind).is_none_or(|now| now == store) {
                            kept.unsure(&site, kind);
                        }
                    }
                    false
                }
                Some((kind, _)) => kept.has(&site, kind).is_some_and(|now| now == store),
            };
            let sent = kept.sent.entry(site).or_default();
            if let Some((kind, value)) = rule.filter(|_| ours) {
                sent.insert(kind.to_owned(), Some(value.to_owned()));
            }
            ours
        });
        self.settle_rules();
        ours
    }

    pub(crate) fn site_rules(
        &self,
        services: Services<'_, dyn BrowserEngine>,
        store: &str,
        origin: &str,
    ) -> impl Future<Output = EngineResult<Value>> + Send + use<> {
        let mut own = self.kept_site_rules(store, origin);
        if let Some(own) = &mut own
            && !own.contains_key("cookies")
        {
            // The engine's own answer for cookies covers a domain's subdomains.
            let above = parents(&plain(origin)).into_iter();
            let above = above.filter_map(|site| self.kept_site_rules(store, &site)?.remove("cookies")).next();
            own.extend(above.map(|value| ("cookies".to_owned(), value)));
        }
        let reply = services.sites().settings(if own.is_some() { UNSET } else { origin });
        async move {
            let answer = reply.await?;
            Ok(match own {
                Some(own) => laid_over(answer, Some(&own)),
                None => answer,
            })
        }
    }

    pub(crate) fn site_rule_origins(
        &self,
        services: Services<'_, dyn BrowserEngine>,
        store: &str,
    ) -> impl Future<Output = EngineResult<Value>> + Send + use<> {
        let own = self.keeps_rules_for(store).then(|| {
            self.with_space_rules(|kept| {
                let sites = kept.book.as_ref().and_then(|book| book.get(store));
                sites.map_or_else(Vec::new, |sites| sites.keys().cloned().collect())
            })
        });
        let reply = own.is_none().then(|| services.sites().origins());
        async move {
            match reply {
                Some(reply) => reply.await,
                None => Ok(json!({ "origins": own.unwrap_or_default() })),
            }
        }
    }

    /// Follows the tabs in front. The focused window goes last, so its space has the say where two show one site.
    pub(crate) fn follow_site_rules(&self, state: &BrowserState) {
        if !self.own_library() || self.is_shutting_down() {
            return;
        }
        let front_of = |window: &WindowId| {
            let tab = state.active_tab(window.as_str()).filter(|tab| !tab.is_incognito())?;
            let origin = ardia_ui::site::model::site_origin(&tab.url)?;
            let store = state.webkit_store(&tab.profile_id);
            let dir = self.webkit_engine_profile_dir(&store);
            Some((store, plain(&origin), dir))
        };
        let focused = crate::reconcile::primary_browser_window(state);
        let others = state.window_order.iter().filter(|window| Some(*window) != focused.as_ref());
        let fronts: Vec<_> = others.chain(&focused).filter_map(front_of).collect();
        self.look_at_deleted_rules();
        if self.with_space_rules(|kept| kept.fronts == fronts) {
            return;
        }
        self.with_space_rules(|kept| {
            for (store, origin, dir) in &fronts {
                if let Some(dir) = dir {
                    kept.claim(dir, store, origin, |_| true);
                }
            }
            kept.fronts = fronts;
        });
        self.settle_rules();
    }

    /// A page in the background gets its space's answers too, unless another space shows the same site.
    pub(crate) fn follow_site_rules_of(&self, tab: &TabId, url: &str) {
        if !self.own_library() || self.is_shutting_down() {
            return;
        }
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()).filter(|tab| !tab.is_incognito()) else {
            return;
        };
        let Some(origin) = ardia_ui::site::model::site_origin(url) else {
            return;
        };
        let (store, origin) = (state.webkit_store(&listed.profile_id), plain(&origin));
        let Some(dir) = self.webkit_engine_profile_dir(&store) else {
            return;
        };
        self.with_space_rules(|kept| {
            let others: Vec<String> = (kept.fronts.iter())
                .filter(|(other, ..)| *other != store)
                .map(|(_, site, _)| site.clone())
                .collect();
            if !others.contains(&origin) {
                kept.claim(&dir, &store, &origin, |site| {
                    !others.iter().any(|front| with_parents(front).iter().any(|needs| needs == site))
                });
            }
        });
        self.settle_rules();
    }

    /// At the next launch a page can be there before its space's answers are. So no "allow" stays behind in the engine:
    /// until then a site can only ask.
    pub(crate) fn take_back_site_rules(&self) {
        if !self.own_library() {
            return;
        }
        let Some(shared) = self.shared_rules_dir() else {
            return;
        };
        self.with_space_rules(|kept| {
            kept.fronts.clear();
            // A space with an engine folder of its own keeps its answers there.
            kept.shown.retain(|(dir, _), _| *dir != shared);
            kept.wide.retain(|(dir, _), _| *dir != shared);
            kept.changed.extend(kept.sent.keys().filter(|(dir, _)| *dir == shared).cloned());
        });
        self.settle_rules();
    }

    /// The quit was called off: every open page gets its space's answers again.
    pub(crate) fn give_site_rules_again(&self) {
        let state = self.store().snapshot();
        self.follow_site_rules(&state);
        for tab in state.tabs.values() {
            if self.engine_tab(&tab.id).is_some() {
                self.follow_site_rules_of(&tab.id, &tab.url);
            }
        }
    }

    fn store_of(&self, tab: &TabId) -> Option<String> {
        let state = self.store().snapshot();
        let store = state.webkit_store(&state.tab(tab.as_str())?.profile_id);
        self.keeps_rules_for(&store).then_some(store)
    }

    /// The engine itself allows a site's pop-ups when a blocked one is opened for good: note it for the tab's space.
    pub(crate) fn note_popups_allowed(&self, tab: &TabId, origin: &str) {
        let Some(store) = self.store_of(tab) else {
            return;
        };
        if let Some(dir) = self.webkit_engine_profile_dir(&store) {
            self.with_space_rules(|kept| {
                let sent = kept.sent.entry((dir, plain(origin))).or_default();
                sent.insert("popups".to_owned(), Some("allow".to_owned()));
            });
        }
        self.note_site_rule(&store, origin, Some(("popups", "allow")));
    }

    /// An answer for this visit only is no rule, but the engine holds it. Noting what it holds keeps it from being taken
    /// for a lasting answer later, and every kind is given again once another space, or none, has the site.
    pub(crate) fn note_visit_answer(&self, tab: &TabId, origin: &str) {
        let Some(store) = self.store_of(tab) else {
            return;
        };
        let Some((engine, dir)) = self.engine().zip(self.webkit_engine_profile_dir(&store)) else {
            return;
        };
        let site = (dir, plain(origin));
        self.with_space_rules(|kept| kept.visited(&site, &store));
        let reply = Services::new(engine.as_ref(), &site.0).sites().settings(&site.1);
        let me = self.weak();
        self.spawn(async move {
            if let (Ok(answer), Some(me)) = (reply.await, me.upgrade()) {
                let holds = answers_beyond(&answer, &Rules::new()).into_iter();
                let holds = holds.map(|(kind, value)| (kind, Some(value)));
                me.with_space_rules(|kept| kept.sent.entry(site).or_default().extend(holds));
            }
        });
    }

    /// The engine saved an answer to a prompt itself: what it holds beyond what it was given is that answer.
    pub(crate) fn keep_prompt_answer(&self, tab: &TabId, origin: &str) {
        let Some(store) = self.store_of(tab) else {
            return;
        };
        let Some((engine, dir)) = self.engine().zip(self.webkit_engine_profile_dir(&store)) else {
            return;
        };
        let origin = plain(origin);
        let site = (dir.clone(), origin.clone());
        let given: Rules = self.with_space_rules(|kept| {
            let sent = kept.sent.get(&site).into_iter().flatten();
            sent.filter_map(|(kind, value)| Some((kind.clone(), value.clone()?))).collect()
        });
        let reply = Services::new(engine.as_ref(), &dir).sites().settings(&origin);
        let me = self.weak();
        self.spawn(async move {
            let (Ok(answer), Some(me)) = (reply.await, me.upgrade()) else {
                return;
            };
            let answers = answers_beyond(&answer, &given);
            me.with_space_rules(|kept| {
                let held = answers.iter().map(|(kind, value)| (kind.clone(), Some(value.clone())));
                kept.sent.entry(site).or_default().extend(held);
            });
            me.edit_rules(&store, &origin, |rules| rules.extend(answers));
            me.settle_rules();
        });
    }
}

/// `https://a.b.example.com` gives `https://b.example.com` and `https://example.com`.
fn parents(origin: &str) -> Vec<String> {
    let Some((scheme, host)) = origin.split_once("://") else {
        return Vec::new();
    };
    let above = host.match_indices('.').map(|(at, _)| &host[at + 1..]);
    above.filter(|host| host.contains('.')).map(|host| format!("{scheme}://{host}")).collect()
}

fn with_parents(origin: &str) -> Vec<String> {
    std::iter::once(origin.to_owned()).chain(parents(origin)).collect()
}

fn answers_beyond(answer: &Value, given: &Rules) -> Rules {
    let rows = answer.get("settings").unwrap_or(answer).as_object();
    (rows.into_iter().flatten())
        .filter(|(_, row)| row["isDefault"] == false)
        .filter_map(|(kind, row)| Some((kind.clone(), row["value"].as_str()?.to_owned())))
        .filter(|(kind, value)| given.get(kind) != Some(value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str = "https://example.com";
    const SUB: &str = "https://mail.example.com";

    fn kept(rows: &[(&str, &str, &str)]) -> Kept {
        let mut book = Book::new();
        for (store, kind, value) in rows {
            let sites = book.entry((*store).into()).or_default();
            sites.entry(TOP.to_owned()).or_default().insert((*kind).into(), (*value).into());
        }
        Kept { book: Some(book), ..Kept::default() }
    }

    fn due(kept: &mut Kept) -> Vec<String> {
        kept.due().into_iter().map(|((_, origin), kind, value)| {
            assert_eq!(origin, TOP);
            format!("{kind}={value}")
        }).collect()
    }

    #[test]
    fn mine_the_engine_is_told_only_what_it_should_hold_and_doesnt() {
        let mut kept = kept(&[
            ("work", "camera", "block"), ("work", "cookies", "allow"),
            ("school", "camera", "allow"), ("school", "cookies", "block"), ("school", "sound", "block"),
        ]);
        kept.claim("dir", "work", TOP, |_| true);
        assert_eq!(due(&mut kept), ["camera=block", "cookies=allow", "sound=default"]);
        kept.claim("dir", "work", TOP, |_| true);
        assert!(due(&mut kept).is_empty(), "once is enough");
        kept.claim("dir", "school", SUB, |site| site != TOP);
        assert!(due(&mut kept).is_empty(), "work has the domain in front");
        kept.claim("dir", "school", SUB, |_| true);
        assert_eq!(due(&mut kept), ["cookies=block"], "a subdomain never changes the domain's camera");
        kept.claim("dir", "school", SUB, |_| true);
        kept.claim("dir", "work", TOP, |_| true);
        assert_eq!(due(&mut kept), ["cookies=allow"], "the last one, the focused window, has the say");
        kept.claim("dir", "school", TOP, |_| true);
        kept.claim("dir", "work", TOP, |_| true);
        assert!(due(&mut kept).is_empty(), "still work's: an answer for this visit goes on");
        kept.sent.values_mut().for_each(|sent| drop(sent.insert("location".into(), Some("default".into()))));
        kept.claim("dir", "school", TOP, |_| true);
        assert_eq!(due(&mut kept), ["camera=allow", "cookies=block", "location=default", "sound=block"]);
        kept.claim("dir", "work", TOP, |_| true);
        due(&mut kept);

        let frame = ("dir".to_owned(), "https://frame.example".to_owned());
        kept.visited(&frame, "school");
        kept.changed.insert(frame.clone());
        assert_eq!(kept.due().len(), KINDS.len(), "a frame's one-visit answer ends when quitting");
        kept.changed.insert(frame);
        assert!(kept.due().is_empty());
        let site = ("dir".to_owned(), TOP.to_owned());
        let told = |value: &str| (site.clone(), "camera".to_owned(), value.to_owned());
        assert!(!kept.answered(told("allow"), false, true), "an answer to an older write says nothing");
        assert!(kept.changed.is_empty());
        kept.answered(told("block"), false, true);
        assert_eq!(due(&mut kept), ["camera=block"], "a refused write is sent again");
    }

    #[test]
    fn mine_a_site_nobody_shows_can_only_ask_and_a_deleted_space_is_forgotten_once_the_engine_agrees() {
        let mut kept = kept(&[
            ("", "camera", "allow"), ("", "sound", "block"), ("", "notifications", "allow"),
            (DELETED, "camera", "default"), ("school", "sound", "allow"),
        ]);
        let site = ("dir".to_owned(), TOP.to_owned());
        kept.unsure(&site, "camera");
        assert_eq!(due(&mut kept), ["camera=default", "notifications=allow", "sound=block"]);
        kept.claim("dir", "school", TOP, |_| true);
        assert_eq!(due(&mut kept), ["camera=default", "notifications=default", "sound=allow"]);
        let told = (site.clone(), "camera".to_owned(), "default".to_owned());
        assert!(!kept.answered(told.clone(), true, false), "only the shared folder counts");
        kept.unsure(&site, "camera");
        assert!(!kept.answered(told.clone(), true, true), "deleted again meanwhile");
        assert_eq!(due(&mut kept), ["camera=default"]);
        assert!(kept.answered(told, true, true));
        assert!(!kept.book.unwrap().contains_key(DELETED));
    }

    #[test]
    fn mine_a_site_gets_only_the_answers_of_the_space_that_shows_it() {
        let personal = json!({ "profile": { "content_settings": { "exceptions": {
            "media_stream_mic": { "https://meet.example:443,*": { "setting": 1 }, "https://[*.]wide.example,*": { "setting": 1 } },
            "notifications": { "http://a.example:80,*": { "setting": 2 } },
            "cookies": { "https://[*.]jar.example:443,*": { "setting": 2 } },
            "storage_access": { "https://[*.]frame.example,https://[*.]top.example": { "setting": 1 } },
        } } } });
        let mut book = Book::from([("".to_owned(), from_preferences(&personal))]);
        assert_eq!(book[""].len(), 3);
        assert_eq!(book[""]["https://jar.example"]["cookies"], "block");
        assert_eq!(book[""]["http://a.example"]["notifications"], "block");
        book.insert("p-1".into(), BTreeMap::from([(
            "https://meet.example".to_owned(),
            Rules::from([("camera".to_owned(), "block".to_owned())]),
        )]));
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let given = Rules::from([pair("microphone", "allow")]);
        let engine = json!({ "settings": {
            "microphone": { "value": "allow", "isDefault": false },
            "location": { "value": "block", "isDefault": false },
            "sound": { "value": "allow", "isDefault": true },
        } });
        let answered = answers_beyond(&engine, &given);
        assert_eq!(answered, Rules::from([pair("location", "block")]), "Personal's own rule isn't School's answer");
        let shown = laid_over(
            json!({ "settings": { "camera": { "value": "ask", "isDefault": true } } }),
            book["p-1"].get("https://meet.example"),
        );
        assert_eq!(parents("https://a.b.example.com"), ["https://b.example.com", "https://example.com"]);
        assert!(parents("http://localhost:80").is_empty());
        let camera = |value: &str| Rules::from([pair("camera", value)]);
        let mut now = Rules::from([pair("camera", "bad"), pair("microphone", "block")]);
        put_back(&mut now, camera("allow"), Some(pair("camera", "bad")));
        assert_eq!(now, Rules::from([pair("camera", "allow"), pair("microphone", "block")]));
        put_back(&mut now, Rules::new(), Some(pair("camera", "bad")));
        assert_eq!(now["camera"], "allow", "a later choice stays");
        assert_eq!(shown["settings"]["camera"], json!({ "value": "block", "isDefault": false }));
    }
}
