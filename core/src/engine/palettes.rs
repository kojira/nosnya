//! NostrDraw addressable colour palettes. Local edits and favourites never reach this publisher.
use super::*;
use serde_json::json;
use std::collections::HashSet;

const KIND: u16 = 31899;

#[derive(uniffi::Record, Clone, Debug)]
pub struct PublicPalette {
    pub pubkey: String,
    pub identifier: String,
    pub author: String,
    pub name: String,
    pub colors: Vec<String>,
    pub naddr: String,
}

fn valid_id(d: &str) -> bool {
    d.len() <= 128
        && d.strip_prefix("palette-").is_some_and(|id| !id.is_empty())
        && !d.chars().any(char::is_control)
}

fn valid(name: &str, colors: &[String]) -> bool {
    !name.trim().is_empty()
        && name.len() <= 256
        && !name.chars().any(char::is_control)
        && (1..=256).contains(&colors.len())
        && colors.iter().all(|c| {
            c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
        })
}

#[derive(serde::Deserialize)]
struct Body {
    name: String,
    colors: Vec<String>,
    #[serde(default)]
    deleted: bool,
}

impl Engine {
    fn palette_row(&self, n: crate::store::FeedNote, d: String) -> Option<PublicPalette> {
        if !valid_id(&d) || n.content.len() > 8192 || self.is_deleted(&n.id, &n.pubkey) {
            return None;
        }
        let body: Body = serde_json::from_str(&n.content).ok()?;
        if body.deleted
            || !valid(&body.name, &body.colors)
            || self.mutes().hides(&n.pubkey, &body.name)
        {
            return None;
        }
        let pk = PublicKey::from_hex(&n.pubkey).ok()?;
        let coordinate = Coordinate::new(Kind::Custom(KIND), pk).identifier(d.clone());
        let relays: Vec<RelayUrl> = self
            .pool
            .urls()
            .into_iter()
            .filter(|r| r.starts_with("wss://") && r.len() <= 256)
            .filter_map(|r| RelayUrl::parse(&r).ok())
            .take(2)
            .collect();
        Some(PublicPalette {
            author: self.name_of(&n.pubkey),
            pubkey: n.pubkey,
            identifier: d,
            name: body.name,
            colors: body.colors,
            naddr: Nip19Coordinate::new(coordinate, relays).to_bech32().ok()?,
        })
    }
}

#[uniffi::export]
impl Engine {
    pub fn palette_version(&self) -> u64 {
        use std::sync::atomic::Ordering::Acquire;
        self.palette_gen.load(Acquire)
            + self.cat_gen.load(Acquire)
            + self.meta_gen.load(Acquire)
            + self.del_gen.load(Acquire)
    }

    pub fn palette_hidden(&self, pubkey: String, name: String) -> bool {
        self.mutes().hides(&pubkey, &name)
    }

    pub fn request_palettes(&self) {
        let mut filters = vec![json!({"kinds":[KIND],"limit":150}).to_string()];
        if let Some(me) = self.my_pubkey() {
            filters.push(json!({"kinds":[KIND],"authors":[me],"limit":100}).to_string())
        }
        self.pool.request_once("palettes", &filters);
    }
    pub fn public_palettes(&self) -> Vec<PublicPalette> {
        let mut rows = self
            .store
            .feed(&json!({"kinds":[KIND]}), 300, None)
            .unwrap_or_default();
        if let Some(me) = self.my_pubkey() {
            rows.extend(
                self.store
                    .feed(&json!({"kinds":[KIND],"authors":[me]}), 100, None)
                    .unwrap_or_default(),
            );
        }
        rows.sort_unstable_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        let mut seen = HashSet::new();
        // Mark the coordinate before decoding: {deleted:true} must mask older revisions.
        let result: Vec<_> = rows
            .into_iter()
            .filter_map(|n| {
                let d = tag_value(&n.tags, "d")?;
                if !seen.insert((n.pubkey.clone(), d.clone())) {
                    return None;
                }
                self.palette_row(n, d)
            })
            .collect();
        self.fetch_profiles(result.iter().map(|p| p.pubkey.as_str()));
        result
    }
    pub fn request_palette(&self, pubkey: String, identifier: String, relays: Vec<String>) {
        if !valid_id(&identifier)
            || PublicKey::from_hex(&pubkey).is_err()
            || self.is_muted(pubkey.clone())
        {
            return;
        }
        let filter =
            json!({"kinds":[KIND],"authors":[pubkey],"#d":[identifier],"limit":1}).to_string();
        self.pool
            .request_once("palette", std::slice::from_ref(&filter));
        self.fetch_address_hints(&pubkey, relays, filter);
        self.fetch_profiles([pubkey.as_str()]);
    }
    pub fn palette_at(&self, pubkey: String, identifier: String) -> Option<PublicPalette> {
        if !valid_id(&identifier) || PublicKey::from_hex(&pubkey).is_err() {
            return None;
        }
        let n = self
            .store
            .feed(
                &json!({"kinds":[KIND],"authors":[pubkey],"#d":[identifier]}),
                1,
                None,
            )
            .ok()?
            .pop()?;
        if n.pubkey != pubkey || tag_value(&n.tags, "d")? != identifier {
            return None;
        }
        self.palette_row(n, identifier)
    }
    pub fn publish_palette(
        &self,
        owner: String,
        identifier: String,
        name: String,
        colors: Vec<String>,
        withdraw: bool,
    ) -> Result<String, NosnyaError> {
        let signer = self
            .keys
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| NosnyaError::Msg("no key".into()))?;
        if signer.pubkey().to_hex() != owner
            || !valid_id(&identifier)
            || (!withdraw && !valid(&name, &colors))
        {
            return Err(NosnyaError::Msg("Invalid palette".into()));
        }
        let body = if withdraw {
            json!({"deleted":true})
        } else {
            json!({"name":name,"colors":colors})
        };
        let b = EventBuilder::new(Kind::Custom(KIND), body.to_string())
            .custom_created_at(self.next_replaceable_at(KIND.into()))
            .tags([Tag::parse(["d", identifier.as_str()])?]);
        self.sign_publish_now(b, &signer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nostrdraw_input_bounds() {
        assert!(valid_id("palette-palette-1000-ab"));
        assert!(!valid_id("palette-"));
        assert!(!valid_id("nostrdraw-favorite-palettes"));
        assert!(!valid_id(&"palette-a".repeat(20)));
        assert!(valid("海", &["#90E0EF".into(), "#90E0EF".into()]));
        assert!(!valid("海", &["#12345g".into()]));
        assert!(!valid("海", &vec!["#abcdef".into(); 257]));
        assert!(!valid("\n", &["#000000".into()]));
    }
}
