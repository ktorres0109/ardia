//! mine: one engine profile for every space, so each extension runs, updates and signs in once.
//!
//! A space that shares Personal's engine profile keeps its own cookies and site data in a container named after
//! itself. While `<data>/mine-one-engine` exists, spaces move over before the engine starts: their site data is
//! copied (never moved), and the old folder stays, so deleting that file puts the space back as it was that day.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use ardia_state::TabId;

use crate::coordinator::AppCoordinator;
use crate::reconcile::chromium_profile_folder;

const SWITCH: &str = "mine-one-engine";
const PERSONAL: &str = "default";
/// What makes a sign-in. Service workers and caches are left out: sites build them again.
const CARRIED: [&str; 8] = [
    "Cookies",
    "Cookies-journal",
    "Device Bound Sessions",
    "Local Storage",
    "IndexedDB",
    "WebStorage",
    "File System",
    "Trust Tokens",
];

/// The engine's ContainerPartitionDomain (ac_container_partitions.cc).
fn container_folder(container: &str) -> String {
    let digest = Sha256::digest(container.as_bytes());
    let hex: String = digest[..16].iter().map(|byte| format!("{byte:02X}")).collect();
    format!("ardia-container-{hex}")
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if text == "LOCK" || text.starts_with("chrome-extension_") {
                continue;
            }
            copy_tree(&entry.path(), &to.join(name))?;
        }
    } else if kind.is_file() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

fn free_name(path: &Path) -> PathBuf {
    (1..)
        .map(|n| path.with_extension(format!("before-{n}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| path.to_owned())
}

/// Copies one folder's site data into a container of the shared engine profile. Nothing is in place until all of it is copied.
fn carry(source: &Path, chromium: &Path, container: &str) -> io::Result<()> {
    let home = chromium.join("Default/Storage/ext").join(container_folder(container));
    let (target, partial) = (home.join("def"), home.join("def.partial"));
    if partial.exists() {
        std::fs::remove_dir_all(&partial)?;
    }
    std::fs::create_dir_all(&partial)?;
    for name in CARRIED {
        let from = source.join(name);
        if from.exists() {
            copy_tree(&from, &partial.join(name))?;
        }
    }
    if target.exists() {
        std::fs::rename(&target, free_name(&target))?;
    }
    std::fs::rename(&partial, &target)
}

fn text<'a>(space: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    space.get(key).and_then(Value::as_str)
}

/// The space's own data, when it isn't Personal's already. Spaces that share one set of sign-ins answer the same id.
fn own_data(id: &str, space: &Map<String, Value>) -> Option<String> {
    let data = text(space, "dataId").unwrap_or(id);
    let plain = !data.is_empty() && !data.contains('@') && !data.starts_with("Profile ");
    (plain && data != PERSONAL && data != "Default" && !space.contains_key("ownContainer"))
        .then(|| data.to_owned())
}

/// Copies what a set of spaces with the same data needs: its sign-ins, and those of each of its containers.
fn carry_all(chromium: &Path, data: &str, containers: &[String]) -> io::Result<()> {
    let folder = chromium.join(chromium_profile_folder(data));
    if folder.is_dir() {
        carry(&folder, chromium, data)?;
    }
    for container in containers {
        let old = folder.join("Storage/ext").join(container_folder(container)).join("def");
        if old.is_dir() {
            carry(&old, chromium, container)?;
        }
    }
    Ok(())
}

/// Says that a space really had no bookmarks when it joined, so having none isn't taken for having lost them.
pub(crate) fn no_bookmarks_note(data_dir: &Path, store: &str) -> PathBuf {
    crate::mine_space_history::file_of(data_dir, store).with_extension("no-bookmarks")
}

/// The app's own copy is all a joined space has, so one with bookmarks the app never saw waits until it was opened once.
fn bookmarks_known(data_dir: &Path, data: &str) -> io::Result<()> {
    let folder = data_dir.join("Chromium").join(chromium_profile_folder(data));
    let stored: Value = match std::fs::read(folder.join("Bookmarks")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => Value::Null,
        Err(problem) => return Err(problem),
    };
    let roots = stored.get("roots").and_then(Value::as_object);
    let any = (roots.into_iter().flatten())
        .any(|(_, root)| root["children"].as_array().is_some_and(|kept| !kept.is_empty()));
    let cache = std::fs::read(data_dir.join("bookmarks-cache.json")).unwrap_or_default();
    let cache: Value = serde_json::from_slice(&cache).unwrap_or_default();
    match (any, cache["trees"].get(data)) {
        (_, Some(_)) => Ok(()),
        (true, None) => Err(io::Error::other("its bookmarks haven't been read yet; open it once first")),
        (false, None) => std::fs::write(no_bookmarks_note(data_dir, data), ""),
    }
}

/// The history and site permissions the engine kept for a space, for the app to keep from now on.
/// Only ever once: a file lost later is never filled again from a folder that holds other spaces' data by then.
fn take_library(data_dir: &Path, folder: &str, store: &str) -> io::Result<()> {
    let taken = crate::mine_space_history::file_of(data_dir, store).with_extension("taken");
    if taken.exists() {
        return Ok(());
    }
    let folder = data_dir.join("Chromium").join(folder);
    crate::mine_space_history::take_over(data_dir, &folder, store)?;
    crate::mine_space_rules::take_over(data_dir, &folder, store)?;
    std::fs::write(taken, "")
}

fn leave_personal(id: &str, space: &mut Map<String, Value>) -> bool {
    let Some(own) = text(space, "ownContainer").map(str::to_owned) else {
        return false;
    };
    space.remove("ownContainer");
    if own == id {
        space.remove("dataId");
    } else {
        space.insert("dataId".into(), json!(own));
    }
    true
}

fn join_personal(data_dir: &Path, spaces: &mut Map<String, Value>) -> bool {
    let chromium = &data_dir.join("Chromium");
    let mut groups: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for (id, space) in spaces.iter() {
        let Some(space) = space.as_object() else {
            continue;
        };
        let Some(data) = own_data(id, space) else {
            continue;
        };
        let (members, containers) = groups.entry(data).or_default();
        members.push(id.clone());
        let listed = space.get("containers").and_then(Value::as_array);
        containers.extend(
            (listed.into_iter().flatten())
                .filter_map(|c| c.get("id").and_then(Value::as_str))
                .map(str::to_owned),
        );
    }
    // From here on the engine's Default folder mixes every space, so Personal's own part is taken out first.
    let joined = |space: &Value| space.get("ownContainer")?.as_str().map(str::to_owned);
    let before: Vec<String> = spaces.values().filter_map(joined).collect();
    if !groups.is_empty() || !before.is_empty() {
        let taken = take_library(data_dir, "Default", "").and_then(|()| {
            (before.iter()).try_for_each(|own| take_library(data_dir, &chromium_profile_folder(own), own))
        });
        if let Err(problem) = taken {
            log::error!("the other spaces stay apart: {problem}");
            return false;
        }
    }
    let mut changed = false;
    for (data, (members, containers)) in groups {
        // The library first: the app keeps it from now on, also for a space that stays apart below.
        let carried = take_library(data_dir, &chromium_profile_folder(&data), &data)
            .and_then(|()| bookmarks_known(data_dir, &data))
            .and_then(|()| carry_all(chromium, &data, &containers));
        if let Err(problem) = carried {
            log::error!("{data} stays apart: {problem}");
            continue;
        }
        for id in members {
            if let Some(space) = spaces.get_mut(&id).and_then(Value::as_object_mut) {
                space.insert("dataId".into(), json!(PERSONAL));
                space.insert("ownContainer".into(), json!(data));
                changed = true;
            }
        }
    }
    changed
}

fn settle(data_dir: &Path) -> io::Result<bool> {
    let file = data_dir.join("session.json");
    let mut session: Value = match std::fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(problem) => return Err(problem),
    };
    let Some(spaces) = session.get_mut("profiles").and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    let changed = if data_dir.join(SWITCH).exists() {
        join_personal(data_dir, spaces)
    } else {
        (spaces.iter_mut())
            .filter_map(|(id, space)| Some(leave_personal(id, space.as_object_mut()?)))
            .fold(false, |any, left| any | left)
    };
    let shared = spaces.iter().all(|(id, space)| {
        id == PERSONAL || space.get("dataId").and_then(Value::as_str) == Some(PERSONAL)
    });
    if changed {
        crate::mine_kit::write_atomic(&file, &serde_json::to_vec(&session)?)?;
    }
    Ok(shared)
}

/// Runs before the engine opens any folder. Answers whether one engine profile serves every space.
pub fn settle_at_launch(data_dir: &Path) -> bool {
    settle(data_dir).unwrap_or_else(|problem| {
        log::error!("the spaces stay as they were: {problem}");
        false
    })
}

impl AppCoordinator {
    /// A tab the engine opened by itself (an extension's tabs.create) has Personal's sign-ins. Noting that makes the
    /// next pass open it again in the space it is listed in.
    pub(crate) fn mine_note_engine_made_tab(&self, tab: &TabId) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        if listed.container_id.is_some() || state.engine_container(listed).is_none() {
            return;
        }
        if let Some(bound) = self.bridge.lock().tab_bindings.get_mut(tab) {
            bound.container = None;
        }
        self.mark_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mine_one_space_that_cannot_be_copied_does_not_hold_the_others_back() {
        let dir = std::env::temp_dir().join(format!("mine-spaces-stuck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Chromium/Profile p-1")).unwrap();
        std::fs::create_dir_all(dir.join("Chromium/Profile p-2")).unwrap();
        std::fs::write(dir.join("Chromium/Profile p-1/Cookies"), "x").unwrap();
        let ext = dir.join("Chromium/Default/Storage/ext");
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join(container_folder("p-2")), "in the way").unwrap();
        let session = json!({"profiles": {"p-1": {"id": "p-1"}, "p-2": {"id": "p-2"}}});
        std::fs::write(dir.join("session.json"), session.to_string()).unwrap();
        std::fs::write(dir.join(SWITCH), "").unwrap();
        for _ in 0..2 {
            assert!(!settle(&dir).unwrap());
        }
        let after = read(&dir.join("session.json"));
        assert_eq!(after["profiles"]["p-1"]["ownContainer"], "p-1");
        assert_eq!(after["profiles"]["p-2"], json!({"id": "p-2"}));
        assert!(!ext.join(container_folder("p-1")).join("def.before-1").exists(), "copied once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mine_a_space_that_waits_for_its_bookmarks_keeps_its_library_and_lost_files_are_not_refilled() {
        let dir = std::env::temp_dir().join(format!("mine-spaces-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (folder, value) in [("Default", 1), ("Profile p-1", 2)] {
            let folder = dir.join("Chromium").join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let rules = json!({"https://a.example:443,*": {"setting": value}});
            let stored = json!({"profile": {"content_settings": {"exceptions": {"sound": rules}}}});
            std::fs::write(folder.join("Preferences"), stored.to_string()).unwrap();
        }
        let marks = json!({"roots": {"other": {"children": [{"type": "url"}]}}});
        std::fs::write(dir.join("Chromium/Profile p-1/Bookmarks"), marks.to_string()).unwrap();
        let session = json!({"profiles": {"default": {"id": "default"}, "p-1": {"id": "p-1"}}});
        std::fs::write(dir.join("session.json"), session.to_string()).unwrap();
        std::fs::write(dir.join(SWITCH), "").unwrap();
        settle(&dir).unwrap();
        assert_eq!(read(&dir.join("session.json")), session, "it waits");
        let rules = dir.join("mine-site-rules.json");
        assert_eq!(read(&rules)["p-1"]["https://a.example"]["sound"], "block", "but its library is kept");

        std::fs::write(dir.join("bookmarks-cache.json"), json!({"trees": {"p-1": []}}).to_string()).unwrap();
        std::fs::remove_file(&rules).unwrap();
        settle(&dir).unwrap();
        assert_eq!(read(&dir.join("session.json"))["profiles"]["p-1"]["ownContainer"], "p-1");
        assert!(!rules.exists(), "the mixed folder is never read again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn read(file: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    }

    #[test]
    fn mine_a_container_folder_is_the_one_the_engine_uses() {
        assert_eq!(
            container_folder("default-work"),
            "ardia-container-18F452C8F70262EDEA0E8B1FF4F8F5C1"
        );
    }

    #[test]
    fn mine_spaces_join_one_engine_profile_with_their_sign_ins_and_can_leave_again() {
        let dir = std::env::temp_dir().join(format!("mine-spaces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let old = dir.join("Chromium/Profile p-1");
        std::fs::create_dir_all(old.join("IndexedDB/https_a.example_0")).unwrap();
        std::fs::create_dir_all(old.join("IndexedDB/chrome-extension_x_0")).unwrap();
        std::fs::write(old.join("Cookies"), "signed in").unwrap();
        let bank = old.join("Storage/ext").join(container_folder("p-1-bank")).join("def");
        std::fs::create_dir_all(&bank).unwrap();
        std::fs::write(bank.join("Cookies"), "bank").unwrap();
        let session = dir.join("session.json");
        let before = json!({"profiles": {
            "default": {"id": "default"},
            "p-1": {"id": "p-1", "name": "School", "containers": [{"id": "p-1-bank"}]},
            "p-2": {"id": "p-2", "dataId": "p-1"},
            "p-3": {"id": "p-3"},
        }, "tabs": [1]});
        std::fs::write(&session, before.to_string()).unwrap();

        assert!(!settle(&dir).unwrap());
        assert_eq!(read(&session), before, "nothing happens until it is switched on");

        std::fs::write(dir.join(SWITCH), "").unwrap();
        assert!(settle(&dir).unwrap());
        let after = read(&session);
        assert_eq!(after["profiles"]["p-1"]["dataId"], "default");
        assert_eq!(after["profiles"]["p-1"]["ownContainer"], "p-1");
        assert_eq!(after["profiles"]["p-2"]["ownContainer"], "p-1", "spaces that shared sign-ins still do");
        assert_eq!(after["profiles"]["p-3"]["ownContainer"], "p-3");
        let bank = dir.join("Chromium/Default/Storage/ext").join(container_folder("p-1-bank"));
        assert_eq!(std::fs::read(bank.join("def/Cookies")).unwrap(), b"bank");
        assert_eq!(after["profiles"]["default"], before["profiles"]["default"]);
        assert_eq!(after["tabs"], before["tabs"]);
        let home = dir.join("Chromium/Default/Storage/ext").join(container_folder("p-1"));
        assert_eq!(std::fs::read(home.join("def/Cookies")).unwrap(), b"signed in");
        assert!(home.join("def/IndexedDB/https_a.example_0").is_dir());
        assert!(!home.join("def/IndexedDB/chrome-extension_x_0").exists());
        assert!(old.join("Cookies").exists(), "the old folder stays");

        std::fs::write(home.join("def/Cookies"), "newer").unwrap();
        settle(&dir).unwrap();
        assert_eq!(std::fs::read(home.join("def/Cookies")).unwrap(), b"newer", "moved once only");

        std::fs::remove_file(dir.join(SWITCH)).unwrap();
        settle(&dir).unwrap();
        assert_eq!(read(&session), before, "leaving restores every space");
        std::fs::write(dir.join(SWITCH), "").unwrap();
        settle(&dir).unwrap();
        assert_eq!(std::fs::read(home.join("def.before-1/Cookies")).unwrap(), b"newer", "never overwritten");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
