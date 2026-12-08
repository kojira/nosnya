//! The object Swift talks to. Owns the tokio runtime, nostrdb and the relay
//! pool, runs cluster discovery, and exposes small records over UniFFI.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use nostr::prelude::*;

use crate::cluster::{self, Query};
use crate::discovery::{self, Collected};
use crate::relay::{ConnState, RelayPool};
use crate::store::{Store, DEFAULT_MAPSIZE};

pub const DEFAULT_CLUSTER: &str = "jp-cluster";
pub const DEFAULT_SEED: &str = "wss://r.kojira.io/";
/// Used when no cluster member is usable (NIP-65 style fallback).
pub const FALLBACK_RELAYS: [&str; 3] = ["wss://yabu.me/", "wss://r.kojira.io/", "wss://x.kojira.io/"];
pub const CONTEXT_ID: &str = "nosra";

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum NosraError {
    #[error("{0}")]
    Msg(String),
}

macro_rules! from_err {
    ($($t:ty),*) => {$(
        impl From<$t> for NosraError {
            fn from(e: $t) -> Self { NosraError::Msg(e.to_string()) }
        }
    )*};
}
from_err!(std::io::Error, crate::store::StoreError, nostr::error::Error, std::convert::Infallible);

/// Swift implements this to hear about changes (batched, at most every 100 ms).
#[uniffi::export(with_foreign)]
pub trait Observer: Send + Sync {
    fn changed(&self);
}

#[derive(uniffi::Record, Clone)]
pub struct Message42 {
    pub id: String,
    pub pubkey: String,
    pub author: String,
    /// kind 0 picture URL, if known
    pub picture: Option<String>,
    pub created_at: u64,
    pub content: String,
    pub reply_to: Option<String>,
    pub mine: bool,
}

#[derive(uniffi::Record, Clone)]
pub struct ChannelRow {
    pub id: String,
    pub name: String,
    pub about: String,
    pub picture: String,
    pub last_at: u64,
    pub last_author: String,
    pub last_content: String,
    pub recent_count: u32,
}

#[derive(uniffi::Record, Clone)]
pub struct RelayRow {
    pub url: String,
    /// "connected" | "connecting" | "disconnected"
    pub state: String,
    pub connect_ms: Option<u32>,
    pub load: Option<u8>,
    /// "active" | "standby" | "busy" | "excluded" | "fallback"
    pub role: String,
    pub note: String,
}

#[derive(uniffi::Record, Clone)]
pub struct ClusterInfo {
    pub enabled: bool,
    pub name: String,
    pub seed: String,
    /// true when using cluster members; false when on fallback relays
    pub using_cluster: bool,
    pub relays: Vec<RelayRow>,
    pub status: String,
}

struct ClusterState {
    enabled: bool,
    name: String,
    seed: String,
    n: usize,
    active: Vec<String>,
    rows: Vec<RelayRow>,
    using_cluster: bool,
    status: String,
    nip11: HashMap<String, Option<String>>,
}

#[derive(uniffi::Object)]
pub struct Engine {
    rt: tokio::runtime::Runtime,
    store: Arc<Store>,
    pool: Arc<RelayPool>,
    keys: Mutex<Option<Keys>>,
    cluster: Arc<Mutex<ClusterState>>,
    observer: Arc<Mutex<Option<Arc<dyn Observer>>>>,
    names: Mutex<HashMap<String, String>>,
    pictures: Mutex<HashMap<String, Option<String>>>,
    /// channel id -> metadata (cleared when kind 40/41 arrive)
    chan_meta: Mutex<HashMap<String, Option<crate::store::ChannelInfo>>>,
    /// bumped whenever profiles / channel metadata arrive
    meta_gen: std::sync::atomic::AtomicU64,
}

/// Upper bound for the small per-engine caches. When exceeded the cache is
/// simply cleared: entries are cheap to rebuild from nostrdb.
const CACHE_MAX: usize = 2000;

fn install_crypto() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        #[allow(deprecated)]
        let p = rustls::crypto::ring::default_provider();
        let _ = p.install_default();
    });
}

#[uniffi::export]
impl Engine {
    /// `data_dir`: app container directory for nostrdb.
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Result<Arc<Self>, NosraError> {
        install_crypto();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let store = Arc::new(Store::open(&format!("{data_dir}/ndb"), DEFAULT_MAPSIZE)?);
        let observer: Arc<Mutex<Option<Arc<dyn Observer>>>> = Arc::new(Mutex::new(None));
        // coalesce change notifications: a flag + a 100 ms ticker
        let dirty = Arc::new(std::sync::atomic::AtomicBool::new(true));
        {
            let dirty = dirty.clone();
            let observer = observer.clone();
            rt.spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                loop {
                    tick.tick().await;
                    if dirty.swap(false, std::sync::atomic::Ordering::AcqRel) {
                        if let Some(o) = observer.lock().unwrap().clone() {
                            o.changed();
                        }
                    }
                }
            });
        }
        let d2 = dirty.clone();
        let pool = Arc::new(RelayPool::new(rt.handle().clone(), store.clone(), Arc::new(move || d2.store(true, std::sync::atomic::Ordering::Release))));
        let engine = Arc::new(Self {
            rt,
            store,
            pool,
            keys: Mutex::new(None),
            cluster: Arc::new(Mutex::new(ClusterState {
                enabled: true,
                name: DEFAULT_CLUSTER.into(),
                seed: DEFAULT_SEED.into(),
                n: 3,
                active: vec![],
                rows: vec![],
                using_cluster: false,
                status: "starting".into(),
                nip11: HashMap::new(),
            })),
            observer,
            names: Mutex::new(HashMap::new()),
            pictures: Mutex::new(HashMap::new()),
            chan_meta: Mutex::new(HashMap::new()),
            meta_gen: std::sync::atomic::AtomicU64::new(0),
        });
        // nostrdb ingests on its own threads; its subscriptions tell us about new notes
        {
            let msg_sub = engine.store.subscribe_kinds(&[42])?;
            let meta_sub = engine.store.subscribe_kinds(&[0, 40, 41])?;
            let weak = Arc::downgrade(&engine);
            engine.rt.spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                loop {
                    tick.tick().await;
                    let Some(e) = weak.upgrade() else { return };
                    let msgs = e.store.poll_new(msg_sub, 256);
                    let meta = e.store.poll_new(meta_sub, 256);
                    if meta > 0 {
                        e.names.lock().unwrap().clear();
                        e.pictures.lock().unwrap().clear();
                        e.chan_meta.lock().unwrap().clear();
                        e.meta_gen.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                    }
                    if msgs + meta > 0 {
                        dirty.store(true, std::sync::atomic::Ordering::Release);
                    }
                }
            });
        }
        Ok(engine)
    }

    pub fn set_observer(&self, observer: Arc<dyn Observer>) {
        *self.observer.lock().unwrap() = Some(observer);
    }

    /// Start: connect to fallback relays at once, then refine with cluster discovery
    /// every 5 minutes. Subscribes to public chat.
    pub fn start(self: Arc<Self>) {
        let fallback: Vec<String> = FALLBACK_RELAYS.iter().map(|s| s.to_string()).collect();
        self.pool.set_relays(&fallback);
        self.pool.subscribe(
            "chat",
            &[
                r#"{"kinds":[42],"limit":500}"#.to_string(),
                r#"{"kinds":[40,41],"limit":200}"#.to_string(),
            ],
        );
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                me.clone().refresh_cluster_inner().await;
                me.fetch_missing_meta();
                tokio::time::sleep(Duration::from_secs(300)).await;
            }
        });
        let me = self.clone();
        self.rt.spawn(async move {
            // channel metadata and profiles trickle in; fetch what is missing a few times
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_secs(3)).await;
                me.fetch_missing_meta();
            }
        });
    }

    pub fn refresh_cluster(self: Arc<Self>) {
        let me = self.clone();
        self.rt.spawn(async move { me.refresh_cluster_inner().await });
    }

    pub fn set_cluster_enabled(self: Arc<Self>, enabled: bool) {
        self.cluster.lock().unwrap().enabled = enabled;
        self.refresh_cluster();
    }

    pub fn cluster_info(&self) -> ClusterInfo {
        let c = self.cluster.lock().unwrap();
        let statuses = self.pool.statuses();
        let mut rows = c.rows.clone();
        for r in rows.iter_mut() {
            if let Some(s) = statuses.iter().find(|s| s.url == r.url) {
                r.state = state_str(s.state).into();
                r.connect_ms = s.connect_ms;
            }
        }
        if !c.using_cluster {
            rows = statuses
                .iter()
                .map(|s| RelayRow {
                    url: s.url.clone(),
                    state: state_str(s.state).into(),
                    connect_ms: s.connect_ms,
                    load: None,
                    role: "fallback".into(),
                    note: s.last_error.clone().unwrap_or_default(),
                })
                .collect();
        }
        ClusterInfo { enabled: c.enabled, name: c.name.clone(), seed: c.seed.clone(), using_cluster: c.using_cluster, relays: rows, status: c.status.clone() }
    }

    // ---- keys ----

    /// Import an nsec / hex secret key. Returns the npub.
    pub fn login(&self, secret: String) -> Result<String, NosraError> {
        let k = Keys::parse(secret.trim())?;
        let npub = k.public_key().to_bech32()?;
        *self.keys.lock().unwrap() = Some(k);
        Ok(npub)
    }

    /// Generate a key pair. Returns the nsec (Swift stores it in the Keychain).
    pub fn generate_key(&self) -> Result<String, NosraError> {
        let k = Keys::generate();
        let nsec = k.secret_key().to_bech32()?;
        *self.keys.lock().unwrap() = Some(k);
        Ok(nsec)
    }

    pub fn my_pubkey(&self) -> Option<String> {
        self.keys.lock().unwrap().as_ref().map(|k| k.public_key().to_hex())
    }

    // ---- chat ----

    pub fn channels(&self, max: u32) -> Vec<ChannelRow> {
        let Ok(list) = self.store.active_channels(3000, max as usize) else { return vec![] };
        list.into_iter()
            .map(|s| {
                let info = self.channel_meta(&s.id);
                ChannelRow {
                    name: info.as_ref().map(|i| i.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("#{}", &s.id[..8])),
                    about: info.as_ref().map(|i| i.about.clone()).unwrap_or_default(),
                    picture: info.as_ref().map(|i| i.picture.clone()).unwrap_or_default(),
                    last_author: self.name_of(&s.last_pubkey),
                    id: s.id,
                    last_at: s.last_at,
                    last_content: s.last_content,
                    recent_count: s.recent_count,
                }
            })
            .collect()
    }

    /// Change token for a channel: differs whenever its newest messages change.
    pub fn channel_version(&self, channel_id: String, limit: u32) -> String {
        let (t, n) = self.store.channel_head(&channel_id, limit as i32);
        let g = self.meta_gen.load(std::sync::atomic::Ordering::Acquire);
        format!("{t}:{n}:{g}")
    }

    /// Newest `limit` messages, oldest first. `before`: page back from this timestamp.
    pub fn messages(&self, channel_id: String, limit: u32, before: Option<u64>) -> Vec<Message42> {
        let me = self.my_pubkey();
        self.store
            .channel_messages(&channel_id, limit, before)
            .unwrap_or_default()
            .into_iter()
            .map(|m| Message42 {
                author: self.name_of(&m.pubkey),
                picture: self.picture_of(&m.pubkey),
                mine: me.as_deref() == Some(m.pubkey.as_str()),
                id: m.id,
                pubkey: m.pubkey,
                created_at: m.created_at,
                content: m.content,
                reply_to: m.reply_to,
            })
            .collect()
    }

    /// Subscribe to one channel's messages and fetch older ones.
    pub fn open_channel(&self, channel_id: String) {
        let f1 = serde_json::json!({"kinds": [42], "#e": [channel_id], "limit": 200}).to_string();
        let f2 = serde_json::json!({"ids": [channel_id]}).to_string();
        let f3 = serde_json::json!({"kinds": [41], "#e": [channel_id], "limit": 5}).to_string();
        self.pool.subscribe(&format!("ch-{}", &channel_id[..12.min(channel_id.len())]), &[f1, f2, f3]);
    }

    pub fn close_channel(&self, channel_id: String) {
        self.pool.unsubscribe(&format!("ch-{}", &channel_id[..12.min(channel_id.len())]));
    }

    /// Post a kind 42 to a channel. Adds the cluster tag when the cluster is on.
    /// Returns the relays it was sent to.
    pub fn post_message(&self, channel_id: String, content: String, reply_to: Option<String>) -> Result<Vec<String>, NosraError> {
        let keys = self.keys.lock().unwrap().clone().ok_or_else(|| NosraError::Msg("no key".into()))?;
        let relay_hint = self.pool.urls().into_iter().next().unwrap_or_default();
        let mut tags = vec![Tag::parse(["e", channel_id.as_str(), relay_hint.as_str(), "root"])?];
        if let Some(r) = reply_to.as_deref() {
            tags.push(Tag::parse(["e", r, relay_hint.as_str(), "reply"])?);
        }
        let (on, name) = {
            let c = self.cluster.lock().unwrap();
            (c.enabled, c.name.clone())
        };
        if on {
            tags.push(Tag::parse([cluster::CLUSTER_TAG, name.as_str()])?);
        }
        let ev = EventBuilder::new(Kind::ChannelMessage, content).tags(tags).finalize(&keys)?;
        let json = ev.as_json();
        self.store.ingest_own_event(&json)?;
        Ok(self.pool.publish(&json))
    }

    pub fn author_name(&self, pubkey: String) -> String {
        self.name_of(&pubkey)
    }

    pub fn author_picture(&self, pubkey: String) -> Option<String> {
        self.store.picture(&pubkey)
    }
}

fn state_str(s: ConnState) -> &'static str {
    match s {
        ConnState::Connected => "connected",
        ConnState::Connecting => "connecting",
        ConnState::Disconnected => "disconnected",
    }
}

impl Engine {
    fn picture_of(&self, pubkey: &str) -> Option<String> {
        if let Some(p) = self.pictures.lock().unwrap().get(pubkey) {
            return p.clone();
        }
        let p = self.store.picture(pubkey);
        if p.is_some() {
            let mut c = self.pictures.lock().unwrap();
            if c.len() >= CACHE_MAX {
                c.clear();
            }
            c.insert(pubkey.to_string(), p.clone());
        }
        p
    }

    fn channel_meta(&self, id: &str) -> Option<crate::store::ChannelInfo> {
        if let Some(m) = self.chan_meta.lock().unwrap().get(id) {
            return m.clone();
        }
        let m = self.store.channel_info(id).ok().flatten();
        let mut c = self.chan_meta.lock().unwrap();
        if c.len() >= CACHE_MAX {
            c.clear();
        }
        c.insert(id.to_string(), m.clone());
        m
    }

    fn name_of(&self, pubkey: &str) -> String {
        if let Some(n) = self.names.lock().unwrap().get(pubkey) {
            return n.clone();
        }
        match self.store.display_name(pubkey) {
            Some(n) => {
                let mut c = self.names.lock().unwrap();
                if c.len() >= CACHE_MAX {
                    c.clear();
                }
                c.insert(pubkey.to_string(), n.clone());
                n
            }
            None => PublicKey::from_hex(pubkey)
                .ok()
                .and_then(|p| p.to_bech32().ok())
                .map(|s| format!("{}…{}", &s[..10], &s[s.len() - 4..]))
                .unwrap_or_else(|| pubkey.chars().take(8).collect()),
        }
    }

    /// Ask relays for channel metadata and profiles we do not have yet.
    fn fetch_missing_meta(&self) {
        let Ok(list) = self.store.active_channels(3000, 100) else { return };
        let mut ids = vec![];
        let mut authors = std::collections::BTreeSet::new();
        for s in &list {
            if self.channel_meta(&s.id).is_none() {
                ids.push(s.id.clone());
            }
            if self.store.display_name(&s.last_pubkey).is_none() {
                authors.insert(s.last_pubkey.clone());
            }
            for m in self.store.channel_messages(&s.id, 50, None).unwrap_or_default() {
                if !self.names.lock().unwrap().contains_key(&m.pubkey) && self.store.display_name(&m.pubkey).is_none() {
                    authors.insert(m.pubkey);
                }
            }
        }
        self.names.lock().unwrap().clear();
        self.pictures.lock().unwrap().clear();
        self.chan_meta.lock().unwrap().clear();
        let mut filters = vec![];
        if !ids.is_empty() {
            filters.push(serde_json::json!({"ids": ids}).to_string());
            filters.push(serde_json::json!({"kinds": [41], "#e": ids}).to_string());
        }
        if !authors.is_empty() {
            let a: Vec<String> = authors.into_iter().take(300).collect();
            filters.push(serde_json::json!({"kinds": [0], "authors": a}).to_string());
        }
        if !filters.is_empty() {
            self.pool.request_once("meta", &filters);
        }
    }

    async fn refresh_cluster_inner(self: Arc<Self>) {
        let (enabled, name, seed, n) = {
            let c = self.cluster.lock().unwrap();
            (c.enabled, c.name.clone(), c.seed.clone(), c.n)
        };
        let fallback: Vec<String> = FALLBACK_RELAYS.iter().map(|s| s.to_string()).collect();
        if !enabled {
            self.pool.set_relays(&fallback);
            let mut c = self.cluster.lock().unwrap();
            c.using_cluster = false;
            c.active.clear();
            c.status = "クラスタはオフ".into();
            return;
        }
        let mut collected = Collected::default();
        // ask the seed and the relays we already use; any of them may carry the reports
        let mut sources = vec![seed.clone()];
        sources.extend(self.pool.urls());
        sources.dedup();
        for s in &sources {
            let _ = discovery::fetch_reports(s, Some(&name), &mut collected).await;
        }
        let mut nip11 = std::mem::take(&mut self.cluster.lock().unwrap().nip11);
        let (reports, nip11) = tokio::task::spawn_blocking(move || {
            let r = discovery::verified(&collected, &mut nip11);
            (r, nip11, collected.frequency)
        })
        .await
        .map(|(r, n, f)| ((r, f), n))
        .unwrap_or_default();
        let (reports, frequency) = reports;
        let now = Timestamp::now().as_secs();
        let by_url: HashMap<String, cluster::Report> = cluster::latest_per_relay(&reports).into_iter().filter_map(|r| Some((r.url.clone()?, r.clone()))).collect();
        let seed_norm = cluster::normalize_relay_url(&seed).unwrap_or(seed.clone());
        let members = cluster::cluster_members(&name, &by_url, &seed_norm);
        let member_reports: Vec<cluster::Report> = members.iter().filter_map(|u| by_url.get(u).cloned()).collect();
        let q = Query { use_: "social", country: Some("JP"), now, frequency: &frequency };
        let ranked = cluster::rank_by_load(&member_reports, CONTEXT_ID, &q);
        let current = self.cluster.lock().unwrap().active.clone();
        let chosen = cluster::reselect(&ranked, &current, n);

        let mut rows = vec![];
        for r in &member_reports {
            let url = r.url.clone().unwrap_or_default();
            let ex = cluster::exclusion(r, &q);
            let (role, note) = if chosen.contains(&url) {
                ("active", format!("load {}", r.load.unwrap_or(0)))
            } else if let Some(e) = ex {
                let why = match e {
                    cluster::Exclusion::Busy => "混雑",
                    cluster::Exclusion::Stale => "申告が古い",
                    cluster::Exclusion::NoLoad => "load なし",
                    cluster::Exclusion::RefusesUse => "social を受けない",
                    cluster::Exclusion::Country => "国の制限",
                };
                (if e == cluster::Exclusion::Busy { "busy" } else { "excluded" }, why.to_string())
            } else {
                ("standby", format!("load {}", r.load.unwrap_or(0)))
            };
            rows.push(RelayRow { url, state: "disconnected".into(), connect_ms: None, load: r.load, role: role.into(), note });
        }
        rows.sort_by_key(|r| (match r.role.as_str() { "active" => 0, "standby" => 1, "busy" => 2, _ => 3 }, r.load.unwrap_or(255)));

        let using = !chosen.is_empty();
        self.pool.set_relays(if using { &chosen } else { &fallback });
        let mut c = self.cluster.lock().unwrap();
        c.nip11 = nip11;
        c.active = chosen;
        c.rows = rows;
        c.using_cluster = using;
        c.status = if using {
            format!("{} のメンバー {} 台から {} 台を使用", name, members.len(), c.active.len())
        } else if reports.is_empty() {
            format!("{name} の申告が見つからないため、既定のリレーを使用")
        } else {
            format!("{name} の相互 peer がまだないため、既定のリレーを使用")
        };
    }
}
