//! mine: while spaces share one engine profile the engine keeps one history for all of them, so the app keeps each
//! space's own in `<data>/mine-history/<space>.json` and never reads the engine's. Once started it stays that way, also
//! after sharing is switched off: Personal's engine list holds every space's pages from then on.

use std::collections::{HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_state::history::{History, HistoryEntry, MAX_ENTRIES};
use ardia_state::{BrowserState, ProfileId};
use parking_lot::Mutex;

use crate::coordinator::AppCoordinator;
use crate::history_sync::merged_history;

const FOLDER: &str = "mine-history";
const BETWEEN_SAVES: Duration = Duration::from_secs(60);
/// Pages visited since the whole file was last written; past this size it is written whole again.
const LOG: &str = "log";
const LOG_MAX: u64 = 512 * 1024;

#[derive(Default)]
pub(crate) struct Kept {
    ready: HashSet<String>,
    saved: HashMap<String, Saved>,
    waiting: bool,
    ours: Option<bool>,
    turn: u64,
    pub(crate) bookmarks_seen: HashSet<String>,
    pub(crate) lost_bookmarks: HashMap<String, bool>,
    /// The last save of each file that landed; `None` once one failed.
    written: Arc<Mutex<HashMap<PathBuf, (u64, Option<u64>)>>>,
}

struct Saved {
    pages: Option<Arc<History>>,
    at: Instant,
    turn: u64,
}

/// The turn of a list no file holds yet.
const NOT_WRITTEN: u64 = u64::MAX;

/// The stamp ties a log to the file it adds to: one left from an older file would bring cleared pages back.
#[derive(serde::Deserialize)]
struct Whole {
    pages: Vec<HistoryEntry>,
}

/// Files from before 2026-12-24 have no stamp, nor have their logs.
fn stamp_in(start: &[u8]) -> u64 {
    let digits = start.trim_ascii_start().strip_prefix(b"{\"stamp\":").unwrap_or_default();
    let digits = digits.iter().take_while(|byte| byte.is_ascii_digit());
    digits.fold(0, |stamp: u64, digit| stamp.wrapping_mul(10).wrapping_add(u64::from(digit - b'0')))
}

fn stamp_of(file: &Path) -> u64 {
    let mut start = [0; 40];
    let read = std::fs::File::open(file).and_then(|mut file| file.read(&mut start));
    stamp_in(&start[..read.unwrap_or(0)])
}

struct Due {
    file: PathBuf,
    turn: u64,
    now: Option<Arc<History>>,
    since: Option<Arc<History>>,
    since_turn: u64,
}

pub(crate) fn file_of(data_dir: &Path, store: &str) -> PathBuf {
    let name: String = (store.chars())
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let name = if name.is_empty() { "personal".into() } else { format!("space-{name}") };
    data_dir.join(FOLDER).join(format!("{name}.json"))
}

pub(crate) fn read(file: &Path) -> std::io::Result<Vec<HistoryEntry>> {
    let there = |file: &Path| match std::fs::read(file) {
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        read => read,
    };
    let bytes = there(file)?;
    let pages = match bytes.is_empty() {
        true => Vec::new(),
        false => match bytes.starts_with(b"[") {
            true => serde_json::from_slice(&bytes),
            false => serde_json::from_slice(&bytes).map(|whole: Whole| whole.pages),
        }
        .unwrap_or_else(|problem| {
            log::error!("a space's history is damaged and was set aside: {problem}");
            let _ = std::fs::rename(file, file.with_extension("unreadable"));
            Vec::new()
        }),
    };
    let since = there(&file.with_extension(LOG))?;
    if since.is_empty() || stamp_in(&since) != stamp_in(&bytes) {
        return Ok(pages);
    }
    let mut history = History::from_entries(pages);
    // A line cut short by a crash is left out.
    for page in since.split(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()) {
        history.upsert(page);
    }
    Ok(history.entries().cloned().collect())
}

fn write(file: &Path, history: Option<&History>) -> std::io::Result<()> {
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
    let entries: Vec<&HistoryEntry> = history.into_iter().flat_map(History::entries).collect();
    let stamp = (stamp_of(file) + 1).max(ardia_state::store::now_ms() as u64);
    let mut bytes = format!("{{\"stamp\":{stamp},\"pages\":").into_bytes();
    serde_json::to_writer(&mut bytes, &entries)?;
    bytes.push(b'}');
    crate::mine_kit::write_atomic(file, &bytes)?;
    match std::fs::remove_file(file.with_extension(LOG)) {
        Err(problem) if problem.kind() != std::io::ErrorKind::NotFound => Err(problem),
        _ => Ok(()),
    }
}

/// Adds only the pages that changed. False when the whole file has to be written: also when a page was removed, so
/// that none of it stays on disk.
fn append(file: &Path, since: Option<&History>, now: Option<&History>) -> std::io::Result<bool> {
    let Some(delta) = since.zip(now).and_then(|(since, now)| now.changed_since(since)) else {
        return Ok(false);
    };
    let log = file.with_extension(LOG);
    let long = std::fs::metadata(&log).is_ok_and(|log| log.len() > LOG_MAX);
    let removed = since.zip(now).is_some_and(|(since, now)| cleared(since, now, &delta.removed));
    if long || removed || !file.exists() {
        return Ok(false);
    }
    let stamp = stamp_of(file);
    let fresh = !log.exists() || stamp_of(&log) != stamp;
    let mut lines = match fresh {
        true => format!("{{\"stamp\":{stamp}}}").into_bytes(),
        false => Vec::new(),
    };
    for page in delta.changed {
        lines.push(b'\n');
        serde_json::to_writer(&mut lines, page)?;
    }
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
    if fresh {
        log.set_len(0)?;
    }
    log.write_all(&lines)?;
    log.sync_data()?;
    Ok(true)
}

fn save_all(due: Vec<Due>, written: &mut HashMap<PathBuf, (u64, Option<u64>)>) {
    for Due { file, turn, now, since, since_turn } in due {
        let (last, landed) = written.get(&file).copied().unwrap_or((0, Some(0)));
        // An older copy never lands over a newer one.
        if last > turn {
            continue;
        }
        let there = landed == Some(since_turn);
        let same = match (&since, &now) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if there && same {
            written.insert(file, (turn, Some(turn)));
            continue;
        }
        let result = match there {
            true => append(&file, since.as_deref(), now.as_deref()),
            false => Ok(false),
        };
        let result = match result {
            Ok(true) => Ok(()),
            _ => write(&file, now.as_deref()),
        };
        if let Err(problem) = &result {
            log::error!("a space's history wasn't saved: {problem}");
        }
        written.insert(file, (turn, result.is_ok().then_some(turn)));
    }
}

/// Takes over what the engine kept for a space, once. Runs before the engine opens the folder.
pub(crate) fn take_over(data_dir: &Path, folder: &Path, store: &str) -> std::io::Result<()> {
    let file = file_of(data_dir, store);
    if file.exists() {
        return Ok(());
    }
    let rows = match folder.join("History").is_file() {
        true => ardia_import_readers::chromium_history::read(folder).map_err(std::io::Error::other)?,
        false => Vec::new(),
    };
    let entries = rows.into_iter().map(|row| entry(row.url, row.title, row.visits, row.last_visit_ms));
    write(&file, Some(&History::from_entries(entries)))
}

fn entry(url: String, title: String, visits: u32, last_visit_ms: f64) -> HistoryEntry {
    HistoryEntry {
        url,
        title,
        favicon: None,
        visits,
        last_visit: last_visit_ms as i64,
        visit_times: vec![last_visit_ms as i64],
    }
}

/// Whether a saved page is gone from the list.
fn pages_left(saved: Option<&History>, now: Option<&History>) -> bool {
    let (Some(saved), Some(now)) = (saved, now) else {
        return saved.is_some_and(|saved| !saved.is_empty());
    };
    match now.changed_since(saved) {
        Some(delta) => cleared(saved, now, &delta.removed),
        None => saved.entries().any(|page| now.get(&page.url).is_none()),
    }
}

/// Whether someone removed one of these pages. A full list also drops its oldest page for each new one, and reading
/// the log back does the same.
fn cleared(saved: &History, now: &History, removed: &[&str]) -> bool {
    let mut gone = removed.iter().filter(|url| now.get(url).is_none()).peekable();
    if gone.peek().is_none() {
        return false;
    }
    let oldest = now.entries().map(|page| page.last_visit).min();
    let oldest = oldest.filter(|_| now.len() >= MAX_ENTRIES);
    gone.any(|url| {
        let visit = saved.get(url).map(|page| page.last_visit);
        visit.zip(oldest).is_none_or(|(visit, oldest)| visit > oldest)
    })
}

impl AppCoordinator {
    /// Whether the app keeps history and site permissions per space itself.
    pub(crate) fn own_library(&self) -> bool {
        if self.store().read(BrowserState::spaces_share_engine) {
            return true;
        }
        let dir = self.config().data_dir.clone();
        *(self.bridge.lock().mine_history.ours)
            .get_or_insert_with(|| dir.is_some_and(|dir| dir.join(FOLDER).is_dir()))
    }

    /// A deleted space leaves no history or site permissions behind.
    pub(crate) fn forget_library_of(&self, store: &str) {
        let used = |s: &BrowserState| s.profiles.values().any(|p| p.webkit_store() == store);
        let Some(file) = self.own_history_file(store) else {
            return;
        };
        if store.is_empty() || !self.own_library() || self.store().read(used) {
            return;
        }
        let (turn, written) = {
            let kept = &mut self.bridge.lock().mine_history;
            kept.ready.remove(store);
            kept.saved.remove(store);
            kept.turn += 1;
            (kept.turn, Arc::clone(&kept.written))
        };
        let mut written = written.lock();
        written.insert(file.clone(), (turn, None));
        for ending in ["json", LOG, "unreadable", "taken", "no-bookmarks", "bookmarks-lost"] {
            match std::fs::remove_file(file.with_extension(ending)) {
                Err(problem) if problem.kind() != std::io::ErrorKind::NotFound => {
                    log::warn!("a deleted space's history is still on disk: {problem}")
                }
                _ => {}
            }
        }
        self.forget_site_rules_of(store);
    }

    /// Pages imported from another browser, which otherwise land only in the engine's own list.
    pub(crate) fn add_to_own_history(
        &self,
        profile: &ProfileId,
        rows: &[crate::import_readers::HistoryEntry],
    ) {
        if !self.own_library() {
            return;
        }
        let rows = rows.iter().map(|row| {
            entry(row.url.clone(), row.title.clone(), row.visits, row.last_visit_ms)
        });
        let added: Vec<HistoryEntry> = rows.collect();
        self.store().edit(|state| {
            state.profile(profile.as_str())?;
            let kept = state.history_of(profile).into_iter().flat_map(|h| h.entries());
            let merged = History::from_entries(merged_history(added.clone(), kept));
            let mut next = state.clone();
            Arc::make_mut(&mut next.history).insert(state.webkit_store(profile), Arc::new(merged));
            Some((next, ()))
        });
    }

    pub(crate) fn own_history_file(&self, store: &str) -> Option<PathBuf> {
        Some(file_of(self.config().data_dir.as_deref()?, store))
    }

    /// `as_saved`: nothing but the file's own pages is in the list, so there is nothing to write yet.
    pub(crate) fn own_history_loaded(&self, store: &str, as_saved: bool) {
        let now = self.store().snapshot().history.get(store).cloned();
        let mut bridge = self.bridge.lock();
        bridge.mine_history.ready.insert(store.to_owned());
        let saved = Saved { pages: now, at: Instant::now(), turn: if as_saved { 0 } else { NOT_WRITTEN } };
        bridge.mine_history.saved.insert(store.to_owned(), saved);
    }

    pub(crate) fn own_history_is_loaded(&self, store: &str) -> bool {
        self.bridge.lock().mine_history.ready.contains(store)
    }

    /// Whether a space's saved pages are still on their way from disk: nothing can be searched or cleared yet.
    pub(crate) fn own_history_pending(&self, store: &str) -> bool {
        self.own_history_file(store).is_some()
            && self.own_library()
            && !self.own_history_is_loaded(store)
    }

    /// Saves what changed: visits at most once a minute, removed pages at once, and all of it when quitting.
    pub(crate) fn save_own_history(&self, quitting: bool) {
        let state = self.store().snapshot();
        if !self.own_library() {
            return;
        }
        let mut due = Vec::new();
        let mut wait = false;
        {
            let mut bridge = self.bridge.lock();
            let kept = &mut bridge.mine_history;
            for store in &kept.ready {
                let now = state.history.get(store).cloned();
                let Some(saved) = kept.saved.get_mut(store) else {
                    continue;
                };
                let same = match (&saved.pages, &now) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                };
                // Quitting looks at every file: one marked as saved may still be on its way there.
                if same && saved.turn != NOT_WRITTEN && !quitting {
                    continue;
                }
                let removed = pages_left(saved.pages.as_deref(), now.as_deref());
                if !quitting && !removed && saved.at.elapsed() < BETWEEN_SAVES {
                    wait = true;
                    continue;
                }
                kept.turn += 1;
                let next = Saved { pages: now.clone(), at: Instant::now(), turn: kept.turn };
                due.push((store.clone(), kept.turn, now, std::mem::replace(saved, next)));
            }
            let waiting = kept.waiting;
            kept.waiting |= wait;
            wait &= !waiting;
        }
        if wait {
            self.later_under("ardia-own-history", crate::counted::token(), BETWEEN_SAVES, |me| {
                me.bridge.lock().mine_history.waiting = false;
                me.save_own_history(false);
            });
        }
        let due: Vec<Due> = (due.into_iter())
            .filter_map(|(store, turn, now, since)| {
                let file = self.own_history_file(&store)?;
                Some(Due { file, turn, now, since: since.pages, since_turn: since.turn })
            })
            .collect();
        // Every wake of the app comes by here, and starting a worker wakes it: with nothing to save that never ends.
        if due.is_empty() {
            return;
        }
        let written = Arc::clone(&self.bridge.lock().mine_history.written);
        // One writer at a time.
        let save = move || save_all(due, &mut written.lock());
        if quitting {
            return save();
        }
        let me = self.weak();
        self.spawn(async move {
            if let Some(me) = me.upgrade() {
                let _ = crate::history_sync::history_worker(&me, save).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_a_page_cleared_from_a_full_history_is_told_from_the_oldest_making_room() {
        let page = |i: usize| entry(format!("https://p.example/{i}"), String::new(), 1, i as f64);
        let full = History::from_entries((1..=MAX_ENTRIES).map(page));
        let mut next = full.clone();
        next.record_visit("https://new.example/", "", None, 1_000_000);
        assert_eq!(next.len(), MAX_ENTRIES);
        assert!(!pages_left(Some(&full), Some(&next)));
        let recent = format!("https://p.example/{}", MAX_ENTRIES - 5);
        let left = full.entries().filter(|page| page.url != recent).cloned();
        let swapped = History::from_entries(left.chain([entry("https://new.example/".into(), String::new(), 1, 1e6)]));
        assert_eq!(swapped.len(), MAX_ENTRIES);
        assert!(pages_left(Some(&full), Some(&swapped)));
    }

    #[test]
    fn mine_a_space_takes_its_old_history_over_once_and_cleared_pages_stay_gone() {
        let dir = std::env::temp_dir().join(format!("mine-history-take-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = |space: &str| dir.join("Chromium").join(space);
        let visit = |space: &str, url: &str, at: i64| {
            std::fs::create_dir_all(folder(space)).unwrap();
            let sql = format!(
                "CREATE TABLE IF NOT EXISTS urls(url,title,visit_count,last_visit_time,hidden);
                 INSERT INTO urls VALUES('{url}','',1,{},0);",
                (at + 11_644_473_600_000) * 1000
            );
            let ran = std::process::Command::new("/usr/bin/sqlite3")
                .arg(folder(space).join("History"))
                .arg(sql)
                .status();
            assert!(ran.unwrap().success());
        };
        let pages = |store: &str| {
            let mut urls: Vec<_> = (read(&file_of(&dir, store)).unwrap().into_iter())
                .map(|page| page.url)
                .collect();
            urls.sort();
            urls
        };
        let take = || {
            take_over(&dir, &folder("Default"), "").unwrap();
            take_over(&dir, &folder("Profile p-1"), "p-1").unwrap();
        };
        visit("Default", "https://both.example/", 1000);
        visit("Profile p-1", "https://both.example/", 1000);
        visit("Profile p-1", "https://class.example/", 1000);
        take();
        assert_eq!(pages(""), ["https://both.example/"]);
        assert_eq!(pages("p-1"), ["https://both.example/", "https://class.example/"]);

        visit("Default", "https://made-in-school.example/", 2000);
        write(&file_of(&dir, "p-1"), None).unwrap();
        take();
        assert_eq!(pages(""), ["https://both.example/"], "another space's pages never reach Personal");
        assert!(pages("p-1").is_empty(), "cleared pages stay cleared");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mine_each_space_has_its_own_history_file_and_a_damaged_one_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("mine-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut history = History::default();
        history.record_visit("https://a.example/", "A", None, 5);
        write(&file_of(&dir, ""), Some(&history)).unwrap();
        write(&file_of(&dir, "p-1"), Some(&History::default())).unwrap();
        let mut now = history.clone();
        now.record_visit("https://b.example/", "B", None, 6);
        now.record_visit("https://a.example/", "A", None, 7);
        assert!(!pages_left(Some(&history), Some(&now)));
        now.record_visit("https://c.example/", "C", None, 8);
        now.remove("https://a.example/");
        assert!(pages_left(Some(&history), Some(&now)), "new pages don't hide a removed one");
        assert_eq!(read(&file_of(&dir, "")).unwrap()[0].url, "https://a.example/");
        assert!(read(&file_of(&dir, "p-1")).unwrap().is_empty());

        let file = file_of(&dir, "");
        let log = file.with_extension(LOG);
        let whole = std::fs::read(&file).unwrap();
        let mut written = HashMap::new();
        let mut save = |turn, since_turn, since: &History, now: &History| {
            let (since, now) = (Some(Arc::new(since.clone())), Some(Arc::new(now.clone())));
            save_all(vec![Due { file: file.clone(), turn, now, since, since_turn }], &mut written);
        };
        let urls = || read(&file).unwrap().into_iter().map(|p| (p.url, p.visits)).collect::<HashMap<_, _>>();
        let mut one = history.clone();
        one.record_visit("https://b.example/", "B", None, 6);
        one.record_visit("https://a.example/", "A", None, 7);
        save(1, 0, &history, &one);
        assert_eq!(std::fs::read(&file).unwrap(), whole, "a visit only adds to the log");
        assert_eq!(urls(), HashMap::from([("https://a.example/".into(), 2), ("https://b.example/".into(), 1)]));
        std::fs::write(&log, [std::fs::read(&log).unwrap(), b"\n{\"url\":\"ht".to_vec()].concat()).unwrap();
        let mut two = one.clone();
        two.record_visit("https://c.example/", "C", None, 8);
        save(2, 1, &one, &two);
        assert_eq!(urls().len(), 3, "a line cut short costs only itself");
        let mut three = two.clone();
        three.record_visit("https://d.example/", "D", None, 9);
        let mut four = three.clone();
        four.record_visit("https://e.example/", "E", None, 10);
        save(4, 3, &three, &four);
        save(3, 2, &two, &three);
        assert_eq!(urls().len(), 5, "a save that came before the one it builds on is written whole");
        let mut five = four.clone();
        five.remove("https://b.example/");
        save(5, 4, &four, &five);
        assert!(!log.exists() && !urls().contains_key("https://b.example/"), "a removed page leaves the disk");

        let mut six = five.clone();
        six.record_visit("https://f.example/", "F", None, 11);
        save(6, 5, &five, &six);
        let old_log = std::fs::read(&log).unwrap();
        write(&file, None).unwrap();
        std::fs::write(&log, old_log).unwrap();
        assert!(urls().is_empty(), "a log left from an older file brings nothing back");
        save(7, NOT_WRITTEN, &six, &six);
        assert_eq!(urls().len(), 5, "a list no file holds is written, also when nothing changed since");

        std::fs::write(&file, serde_json::to_vec(&[history.entries().next().unwrap()]).unwrap()).unwrap();
        std::fs::write(&log, [b"\n".to_vec(), serde_json::to_vec(six.get("https://f.example/").unwrap()).unwrap()].concat()).unwrap();
        assert_eq!(urls().len(), 2, "files from before the stamp still read");

        std::fs::remove_file(&log).unwrap();
        std::fs::write(file_of(&dir, ""), "torn").unwrap();
        assert!(read(&file_of(&dir, "")).unwrap().is_empty());
        assert!(dir.join(FOLDER).join("personal.unreadable").exists(), "a damaged file is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
