use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ardia_state::TabId;
use ardia_ui::host::MinePreview;
use serde_json::Value;

use crate::coordinator::AppCoordinator;
use crate::mine_kit::{SiteSet, posted};

const FRESH: Duration = Duration::from_secs(30);
const DEADLINE: Duration = Duration::from_secs(6);

static OFF: SiteSet = SiteSet::new("mine-previews-off.json");
static READ: Mutex<Option<HashMap<TabId, Reading>>> = Mutex::new(None);

struct Reading {
    at: Instant,
    shown: MinePreview,
}

const UNREAD_MAIL: &str = r#"const answer = (value) => post("result", JSON.stringify(value));
if (location.hostname !== "mail.google.com") {
  answer(location.hostname === "accounts.google.com" ? { signedOut: true } : { away: true });
} else {
  const account = (location.pathname.match(/^\/mail\/u\/(\d+)/) || [])[1] || "0";
  const request = new XMLHttpRequest();
  request.open("GET", `/mail/u/${account}/feed/atom`);
  request.responseType = "document";
  request.onerror = () => answer({ failed: true });
  request.onload = () => {
    const feed = request.responseXML;
    const text = (node, path) => node.querySelector(path)?.textContent || "";
    if (request.status === 401) return answer({ signedOut: true });
    if (request.status !== 200 || !feed) return answer({ failed: true });
    answer({
      unread: Number(text(feed, "fullcount")) || 0,
      rows: [...feed.querySelectorAll("entry")].slice(0, 5).map((e) => [text(e, "author > name"), text(e, "title")]),
    });
  };
  request.send();
}"#;

#[derive(serde::Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Answer {
    signed_out: bool,
    away: bool,
    unread: Option<u32>,
    rows: Vec<(String, String)>,
}

fn shown(answer: Option<Value>) -> MinePreview {
    let Some(answer) = answer.and_then(posted::<Answer>) else {
        return MinePreview::Failed;
    };
    match answer.unread {
        _ if answer.signed_out => MinePreview::SignedOut,
        _ if answer.away => MinePreview::Asleep,
        Some(unread) => MinePreview::Mail {
            unread,
            rows: answer.rows,
        },
        None => MinePreview::Failed,
    }
}

impl AppCoordinator {
    pub(crate) fn mine_preview_on(&self, id: &str) -> bool {
        let off = OFF.sites(self.config().data_dir.as_deref());
        !off.contains("all") && !off.contains(id)
    }

    pub(crate) fn mine_preview_switch(&self, id: &str) -> bool {
        !OFF.sites(self.config().data_dir.as_deref()).contains(id)
    }

    pub(crate) fn mine_flip_preview(&self, id: &str) {
        if let Some(data_dir) = self.config().data_dir.clone() {
            OFF.toggle(&data_dir, id);
        }
    }

    pub(crate) fn mine_preview(&self, tab: &TabId) -> MinePreview {
        let mut read = READ.lock().unwrap();
        let reading = read.get_or_insert_with(HashMap::new).get(tab);
        let kept = reading.map(|reading| reading.shown.clone());
        if reading.is_some_and(|reading| reading.at.elapsed() < FRESH) {
            return kept.unwrap_or(MinePreview::Loading);
        }
        if !crate::webkit::page::has(tab) && self.engine_tab(tab).is_none() {
            return kept.unwrap_or(MinePreview::Asleep);
        }
        let waiting = match kept {
            Some(mail @ MinePreview::Mail { .. }) => mail,
            _ => MinePreview::Loading,
        };
        read.get_or_insert_with(HashMap::new).insert(
            tab.clone(),
            Reading {
                at: Instant::now(),
                shown: waiting.clone(),
            },
        );
        drop(read);
        let reply = self.evaluate_page_within(tab, UNREAD_MAIL, DEADLINE);
        let (me, tab) = (self.weak(), tab.clone());
        self.spawn(async move {
            let answer = reply.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            if let Some(reading) = READ.lock().unwrap().get_or_insert_with(HashMap::new).get_mut(&tab) {
                reading.shown = shown(answer);
            }
            me.signal.emit(ardia_ui::host_data::HostTopics::PAGE);
        });
        waiting
    }

    pub(crate) fn mine_retry_preview(&self, tab: &TabId) {
        READ.lock().unwrap().get_or_insert_with(HashMap::new).remove(tab);
        self.signal.emit(ardia_ui::host_data::HostTopics::PAGE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mine_a_mail_preview_tells_signed_out_and_broken_from_empty() {
        assert_eq!(shown(Some(json!({ "signedOut": true }))), MinePreview::SignedOut);
        assert_eq!(shown(Some(json!({ "failed": true }))), MinePreview::Failed);
        assert_eq!(shown(Some(json!({ "away": true }))), MinePreview::Asleep);
        assert_eq!(shown(None), MinePreview::Failed);
        assert_eq!(
            shown(Some(json!({ "unread": 0, "rows": [] }))),
            MinePreview::Mail { unread: 0, rows: Vec::new() }
        );
    }
}
