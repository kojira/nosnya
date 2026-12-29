//! Terms never enter relay filters. Only the matching installation can fetch
//! its recent event IDs; no post bodies are stored.
use super::*;
use rusqlite::{Result, Transaction};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) fn cutoff(now: u64) -> u64 {
    now.saturating_sub(7 * 86400)
}
#[derive(Default)]
pub(super) struct List {
    at: u64,
    id: String,
    pub(super) people: HashSet<String>,
}
pub(super) type Contacts = Arc<Mutex<HashMap<String, List>>>;

/// Owners whose follow list matters: following-only keywords, or links from strangers hidden.
const LISTED: &str = "SELECT owner FROM keyword JOIN device USING(key) WHERE limited
 UNION SELECT owner FROM topic JOIN device USING(key) WHERE target='links'";

pub(super) fn replace(
    tx: &Transaction<'_>,
    key: &str,
    owner: &str,
    terms: BTreeMap<String, bool>,
    t: u64,
) -> Result<bool> {
    let previous = tx
        .prepare("SELECT word,limited FROM keyword WHERE key=?")?
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<BTreeMap<String, bool>>>()?;
    let size = terms.len();
    let terms: BTreeMap<_, _> = terms
        .into_iter()
        .map(|(w, f)| (w.to_ascii_lowercase(), f))
        .collect();
    if terms.len() != size {
        return Ok(false);
    }
    if !terms.is_empty() {
        tx.execute(
            "INSERT INTO topic VALUES(?,?)",
            params![format!("k{key}"), key],
        )?;
    }
    if terms == previous {
        return Ok(true);
    }
    // A scope edit cannot leave an old unrestricted result in a restricted inbox.
    tx.execute("DELETE FROM inbox WHERE key=?", [key])?;
    tx.execute("DELETE FROM keyword WHERE key=?", [key])?;
    for (word, limited) in terms {
        tx.execute(
            "INSERT INTO keyword VALUES (?,?,?,?)",
            params![key, word, limited, t],
        )?;
    }
    let total: i64 = tx.query_row(
        "SELECT count(DISTINCT word) FROM keyword JOIN device USING(key) WHERE owner=?",
        [owner],
        |r| r.get(0),
    )?;
    Ok(total <= 3)
}

impl App {
    pub(super) fn inbox(&self, key: &str, request: Inbox) -> Result<Option<Vec<String>>> {
        let db = self.db.lock().unwrap();
        if !db.prepare("SELECT 1 FROM device JOIN badge USING(key) WHERE key=? AND owner=? AND revision=? AND session=?")?.exists(params![key,request.owner,request.revision,request.session])? {return Ok(None);}
        let mut query = db.prepare(
            "SELECT id FROM inbox WHERE key=? AND created>? ORDER BY created DESC,id LIMIT 100",
        )?;
        let values = query
            .query_map(params![key, cutoff(self.clock.now())], |r| r.get(0))?
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(values))
    }
    pub(super) fn keyword_filters(
        &self,
        db: &Connection,
        requests: &mut Vec<String>,
        since: u64,
    ) -> Result<()> {
        let mut query = db.prepare(&format!("{LISTED} ORDER BY owner"))?;
        let owners = query
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>>>()?;
        self.follows
            .lock()
            .unwrap()
            .retain(|k, _| owners.binary_search(k).is_ok());
        for (i, group) in owners.chunks(200).enumerate() {
            requests.push(json!(["REQ",format!("f{i}"),{"kinds":[3],"authors":group}]).to_string());
        }
        if db.prepare("SELECT 1 FROM keyword")?.exists([])? {
            requests.push(json!(["REQ","posts",{"kinds":[1,42],"since":since}]).to_string());
        }
        Ok(())
    }
    pub(super) fn contacts(&self, ev: &Event) -> Result<()> {
        let pk = ev.pubkey.to_hex();
        let at = ev.created_at.as_secs();
        if at > self.clock.now() + WINDOW
            || ev.tags.iter().any(|tag| tag.as_slice()[0] == "h")
            || ev.verify().is_err()
        {
            return Ok(());
        }
        let db = self.db.lock().unwrap();
        if !db
            .prepare(&format!("SELECT 1 FROM ({LISTED}) WHERE owner=?"))?
            .exists([&pk])?
        {
            return Ok(());
        }
        let mut lists = self.follows.lock().unwrap();
        let eid = ev.id.to_hex();
        if lists
            .get(&pk)
            .is_some_and(|old| old.at > at || (old.at == at && old.id <= eid))
        {
            return Ok(());
        }
        let people = ev
            .tags
            .iter()
            .filter_map(|t| match t.as_slice() {
                [p, k, ..] if p == "p" && id(k) => Some(k.clone()),
                _ => None,
            })
            .collect();
        lists.insert(
            pk,
            List {
                at,
                id: eid,
                people,
            },
        );
        Ok(())
    }
    pub(super) fn keyword_hits(
        &self,
        tx: &Transaction<'_>,
        event: &Event,
        post: &mutes::Post<'_>,
        lists: &HashMap<String, List>,
        targets: &mut HashSet<String>,
    ) -> Result<()> {
        let mut q=tx.prepare_cached("SELECT key,owner,word,limited FROM keyword JOIN device USING(key) WHERE started<=?1 AND owner<>?2 AND NOT EXISTS(SELECT 1 FROM muted WHERE muted.key=keyword.key AND prefix=?3)")?;
        let author = event.pubkey.to_hex();
        let at = event.created_at.as_secs();
        let mut rows = q.query(params![at, author, muted_prefix(&author)])?;
        let mut text = None;
        while let Some(row) = rows.next()? {
            let word: String = row.get(2)?;
            if !text
                .get_or_insert_with(|| event.content.to_ascii_lowercase())
                .contains(&word)
            {
                continue;
            }
            let owner: String = row.get(1)?;
            if row.get::<_, bool>(3)?
                && !lists
                    .get(&owner)
                    .is_some_and(|l| l.people.contains(&author))
            {
                continue;
            }
            let key: String = row.get(0)?;
            if post.hidden(tx, lists, &key, &owner)? {
                continue;
            }
            if targets.insert(format!("k{key}")) {
                tx.execute(
                    "INSERT OR IGNORE INTO inbox VALUES(?,?,?)",
                    params![key, event.id.to_hex(), at],
                )?;
                tx.execute("DELETE FROM inbox WHERE key=?1 AND id IN (SELECT id FROM inbox WHERE key=?1 ORDER BY created DESC,id LIMIT -1 OFFSET 100)",[&key])?;
            }
        }
        Ok(())
    }
}
