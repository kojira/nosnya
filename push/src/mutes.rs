//! Stays quiet about what the app hides or folds. The rules are the app's own
//! (`mute_rules`); this side only supplies each installation's settings.
use super::*;
use std::collections::HashMap;

/// `topic` target of installations that hide links from people they do not follow.
pub(super) const LINKS: &str = "links";

pub(super) struct Post<'a> {
    event: &'a Event,
    /// The post inside a repost. The app folds the repost when this one is muted.
    original: Option<Event>,
}
impl<'a> Post<'a> {
    /// `target` is the post a reaction or repost refers to.
    pub(super) fn new(event: &'a Event, target: Option<&str>) -> Self {
        let original = matches!(event.kind.as_u16(), 6 | 16)
            .then(|| Event::from_json(&event.content).ok())
            .flatten()
            .filter(|o| Some(o.id.to_hex().as_str()) == target && o.verify().is_ok());
        Self { event, original }
    }
    /// The author of `event` is checked by the routing queries already.
    pub(super) fn hidden(
        &self,
        db: &Connection,
        follows: &HashMap<String, keywords::List>,
        key: &str,
        owner: &str,
    ) -> rusqlite::Result<bool> {
        let words = db
            .prepare_cached("SELECT word FROM muted_word WHERE key=?")?
            .query_map([key], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        if mute_rules::has_muted_word(&words, &self.event.content) {
            return Ok(true);
        }
        if let Some(original) = &self.original {
            let author = original.pubkey.to_hex();
            if mute_rules::has_muted_word(&words, &original.content)
                || db
                    .prepare_cached("SELECT 1 FROM muted WHERE key=? AND prefix=?")?
                    .exists(params![key, muted_prefix(&author)])?
            {
                return Ok(true);
            }
        }
        let tags = self.event.tags.iter().map(|t| t.as_slice());
        if !mute_rules::is_linked_reply(
            self.event.kind.as_u16().into(),
            &self.event.content,
            tags,
            Some(owner),
        ) {
            return Ok(false);
        }
        // Without the list yet, a friend cannot be told from a stranger: notify.
        Ok(follows
            .get(owner)
            .is_some_and(|l| !l.people.contains(&self.event.pubkey.to_hex()))
            && db
                .prepare_cached("SELECT 1 FROM topic WHERE target=? AND key=?")?
                .exists(params![LINKS, key])?)
    }
}
