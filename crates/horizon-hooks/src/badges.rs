//! Verified online Drift players shown with the Drift badge before their usernames.
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, RwLock};

static SHOW: AtomicBool = AtomicBool::new(false);
static VISIBLE: AtomicBool = AtomicBool::new(false);
static HAS_ONLINE: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static ONLINE_EPOCH: AtomicU64 = AtomicU64::new(0);
static URL: OnceLock<Mutex<String>> = OnceLock::new();
static ONLINE: OnceLock<RwLock<HashSet<u128>>> = OnceLock::new();
static WATCHED: OnceLock<Mutex<Vec<u128>>> = OnceLock::new();

/// Configured by the product library: whether to render badges, whether to broadcast this
/// player's verified UUID, and the WebSocket URL (`wss://.../v1/ws`).
pub fn configure(show: bool, visible: bool, url: &str) {
    let url_cell = URL.get_or_init(|| Mutex::new(String::new()));
    let mut changed = SHOW.swap(show, Relaxed) != show;
    changed |= VISIBLE.swap(visible, Relaxed) != visible;
    {
        let mut current = url_cell.lock().unwrap_or_else(|e| e.into_inner());
        if *current != url {
            url.clone_into(&mut current);
            changed = true;
        }
    }
    if changed {
        if !show {
            clear();
        }
        ONLINE_EPOCH.fetch_add(1, Relaxed);
        EPOCH.fetch_add(1, Relaxed);
    }
}

/// Increments whenever the set of visible Drift players or `show` changes (for tab list caching).
pub fn online_epoch() -> u64 {
    ONLINE_EPOCH.load(Relaxed)
}

/// `(show_badges, broadcast_self, ws_url, config_epoch)`.
pub fn config() -> (bool, bool, String, u64) {
    let url = URL
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    (
        SHOW.load(Relaxed),
        VISIBLE.load(Relaxed),
        url,
        EPOCH.load(Relaxed),
    )
}

/// Replace the verified online Drift players visible on the current server.
pub fn set_online(uuids: HashSet<u128>) {
    HAS_ONLINE.store(!uuids.is_empty(), Relaxed);
    let cell = ONLINE.get_or_init(|| RwLock::new(HashSet::new()));
    let mut guard = cell.write().unwrap_or_else(|e| e.into_inner());
    if *guard != uuids {
        *guard = uuids;
        ONLINE_EPOCH.fetch_add(1, Relaxed);
    }
}

/// Clear all known Drift players (on disconnect, disable, or reset).
pub fn clear() {
    HAS_ONLINE.store(false, Relaxed);
    if let Some(cell) = ONLINE.get() {
        let mut guard = cell.write().unwrap_or_else(|e| e.into_inner());
        if !guard.is_empty() {
            guard.clear();
            ONLINE_EPOCH.fetch_add(1, Relaxed);
        }
    }
}

/// Fast-path check used when building nametags and the tab list.
pub fn is_drift_player(uuid: u128) -> bool {
    if !SHOW.load(Relaxed) || !HAS_ONLINE.load(Relaxed) {
        return false;
    }
    ONLINE
        .get()
        .and_then(|cell| cell.read().ok().map(|set| set.contains(&uuid)))
        .unwrap_or(false)
}

/// UUIDs currently seen on the player list for the background presence thread to query.
pub fn set_watched(uuids: Vec<u128>) {
    let cell = WATCHED.get_or_init(|| Mutex::new(Vec::new()));
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = uuids;
}

/// Snapshot of UUIDs to query against the presence server.
pub fn watched() -> Vec<u128> {
    WATCHED
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
