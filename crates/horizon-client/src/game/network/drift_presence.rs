//! Background WebSocket client for verified online Drift player badges (`/v1/ws`).
//!
//! Proves ownership of the active online-mode Microsoft account using Mojang's
//! `sessionserver.mojang.com/session/minecraft/join` challenge. Offline accounts
//! never connect and never receive or broadcast a badge.

use super::Game;
use horizon_client::auth;
use horizon_hooks::{badges, link, web};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::Message;

const HEARTBEAT_EVERY: Duration = Duration::from_secs(25);
const QUERY_EVERY: Duration = Duration::from_secs(10);
const RETRY_DELAY: Duration = Duration::from_secs(20);
const MAX_BATCH: usize = 64;

static STARTED: AtomicBool = AtomicBool::new(false);
static LAST_SYNC: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

/// How long the connection is listened to before something may be sent.
const LISTEN: Duration = Duration::from_millis(250);

/// Starts the worker once an online account plays.
fn start() {
    if auth::current().is_some() && !STARTED.swap(true, Relaxed) {
        let _ = thread::Builder::new()
            .name("drift-presence".into())
            .spawn(worker);
    }
}

/// Sends a question of a crate above the engine (`horizon_hooks::web`) and keeps the answer.
fn send_question(question: &web::Question) {
    use std::io::Read;
    if let Some(own) = &question.own {
        let (status, body) = auth::ask_own(auth::current().as_deref(), own);
        web::engine::answered(question.id, status, body);
        return;
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(15))
        .build();
    let response = match &question.body {
        Some(body) => agent
            .post(&question.url)
            .set("Content-Type", "application/json")
            .send_string(body),
        None => agent.get(&question.url).call(),
    };
    let (status, body) = match response {
        Ok(response) | Err(ureq::Error::Status(_, response)) => {
            let status = response.status();
            let mut body = String::new();
            let most = web::LARGEST as u64;
            match response.into_reader().take(most).read_to_string(&mut body) {
                Ok(_) => (status, body),
                Err(_) => (0, String::new()),
            }
        }
        Err(_) => (0, String::new()),
    };
    web::engine::answered(question.id, status, body);
}

impl Game<'_> {
    /// Runs on every frame, the title screen's included: the connection a crate above the engine
    /// wants (`horizon_hooks::link`) and its questions.
    pub(in crate::game) fn tick_drift_link(&self) {
        if link::engine::wanted() && !badges::config().2.is_empty() {
            start();
        }
        while let Some(question) = web::engine::take() {
            let id = question.id;
            let sent = thread::Builder::new()
                .name("web-question".into())
                .spawn(move || send_question(&question));
            if sent.is_err() {
                web::engine::answered(id, 0, String::new());
            }
        }
    }

    /// Updates the watched player UUIDs for the current multiplayer server and starts
    /// the background presence worker once badges are enabled with an online account.
    pub(super) fn tick_drift_presence(&self) {
        let Some(remote) = &self.remote else {
            return;
        };
        let (show, visible, url, _) = badges::config();
        if url.is_empty() || (!show && !visible) {
            return;
        }
        let cell = LAST_SYNC.get_or_init(|| Mutex::new(None));
        let Ok(mut last) = cell.try_lock() else {
            return;
        };
        let now = Instant::now();
        if last.is_some_and(|at| now.duration_since(at) < Duration::from_secs(2)) {
            return;
        }
        *last = Some(now);
        drop(last);

        let mut uuids: Vec<u128> = Vec::with_capacity(remote.players.len() + 1);
        uuids.push(remote.profile);
        uuids.extend(remote.players.keys().copied());
        uuids.sort_unstable();
        uuids.dedup();
        badges::set_watched(uuids);

        start();
    }
}

fn format_uuid(uuid: u128) -> String {
    let b = uuid.to_be_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

fn parse_uuid(text: &str) -> Option<u128> {
    let mut hex = String::with_capacity(32);
    for ch in text.chars() {
        if ch == '-' {
            continue;
        }
        if !ch.is_ascii_hexdigit() {
            return None;
        }
        hex.push(ch);
    }
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

fn worker() {
    let mut next_retry = Instant::now();
    loop {
        let (show, visible, url, epoch) = badges::config();
        let session = auth::current();
        let idle = url.is_empty() || (!show && !visible && !link::engine::wanted());
        let Some(session) = session.filter(|_| !idle) else {
            link::engine::set(link::Link::Off);
            badges::clear();
            thread::sleep(Duration::from_secs(3));
            continue;
        };
        link::engine::set(link::Link::Connecting);
        if Instant::now() < next_retry {
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        let ok = run_connection(&url, &session, visible, epoch);
        link::engine::set(link::Link::Connecting);
        badges::clear();
        if !ok {
            next_retry = Instant::now() + RETRY_DELAY;
        } else {
            next_retry = Instant::now() + Duration::from_secs(2);
        }
    }
}

// The server has already verified this account. Publish its badge once,
// without waiting for every batch of the first roster query.
fn accept_ready(text: &str, profile: u128, visible: bool, epoch: u64) -> bool {
    let Ok(reply) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    if reply["type"] != "ready" || reply["uuid"].as_str().and_then(parse_uuid) != Some(profile) {
        return false;
    }
    let (show, still_visible, _, current_epoch) = badges::config();
    if visible && show && still_visible && current_epoch == epoch {
        badges::set_online(HashSet::from([profile]));
    }
    true
}

fn run_connection(url: &str, session: &auth::AuthSession, visible: bool, start_epoch: u64) -> bool {
    let Ok((mut socket, _)) = tungstenite::connect(url) else {
        return false;
    };
    if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));
    } else if let tungstenite::stream::MaybeTlsStream::Rustls(tls) = socket.get_mut() {
        let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = tls.sock.set_write_timeout(Some(Duration::from_secs(10)));
    }

    // 1. Read challenge from backend.
    let server_id = match socket.read() {
        Ok(Message::Text(text)) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(|v| v.get("type").and_then(Value::as_str) == Some("challenge"))
            .and_then(|v| {
                v.get("server_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }),
        _ => None,
    };
    let Some(server_id) = server_id else {
        return false;
    };

    // 2. Prove account ownership directly to Mojang (access token never leaves the client).
    if auth::join_server(session, &server_id).is_err() {
        return false;
    }

    // 3. Send hello.
    let hello = serde_json::json!({
        "type": "hello",
        "username": session.name,
        "visible": visible,
    });
    if socket
        .send(Message::Text(hello.to_string().into()))
        .is_err()
    {
        return false;
    }

    // 4. Wait for ready confirmation.
    let Ok(Message::Text(text)) = socket.read() else {
        return false;
    };
    if !accept_ready(&text, session.uuid, visible, start_epoch) {
        return false;
    }

    let listen = Some(LISTEN);
    let _ = match socket.get_mut() {
        tungstenite::stream::MaybeTlsStream::Plain(tcp) => tcp.set_read_timeout(listen),
        tungstenite::stream::MaybeTlsStream::Rustls(tls) => tls.sock.set_read_timeout(listen),
        _ => Ok(()),
    };
    link::engine::set(link::Link::Open(session.uuid));

    let mut last_heartbeat = Instant::now();
    let mut last_query = Instant::now() - QUERY_EVERY;
    let mut last_watched: Vec<u128> = Vec::new();
    let mut last_visible = visible;
    let mut last_url = url.to_owned();
    let mut last_epoch = start_epoch;
    let mut pending_online: HashSet<u128> = HashSet::new();
    let mut remaining_replies = 0usize;

    loop {
        let (show, curr_visible, curr_url, curr_epoch) = badges::config();
        if !auth::is_current(session) {
            // Another account plays: it proves itself on a connection of its own.
            let _ = socket.close(None);
            return true;
        }
        if curr_url != last_url || curr_url.is_empty() || (!show && !curr_visible && !link::engine::wanted()) {
            let _ = socket.close(None);
            return true;
        }
        if curr_epoch != last_epoch {
            last_epoch = curr_epoch;
            last_url = curr_url;
        }
        if curr_visible != last_visible {
            last_visible = curr_visible;
            let msg = serde_json::json!({ "type": "visibility", "visible": curr_visible });
            if socket.send(Message::Text(msg.to_string().into())).is_err() {
                return false;
            }
        }
        let now = Instant::now();
        if now.duration_since(last_heartbeat) >= HEARTBEAT_EVERY {
            last_heartbeat = now;
            if socket
                .send(Message::Text("{\"type\":\"heartbeat\"}".into()))
                .is_err()
            {
                return false;
            }
        }
        while let Some(data) = link::engine::next() {
            let Ok(data) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let message = serde_json::json!({ "type": "app", "data": data });
            if socket
                .send(Message::Text(message.to_string().into()))
                .is_err()
            {
                return false;
            }
        }
        let watched = badges::watched();
        let should_query = show
            && !watched.is_empty()
            && (watched != last_watched || now.duration_since(last_query) >= QUERY_EVERY);
        if should_query {
            last_watched.clone_from(&watched);
            last_query = now;
            pending_online.clear();
            remaining_replies = 0;
            for chunk in watched.chunks(MAX_BATCH) {
                let ids: Vec<String> = chunk.iter().copied().map(format_uuid).collect();
                let msg = serde_json::json!({ "type": "query", "uuids": ids });
                if socket.send(Message::Text(msg.to_string().into())).is_err() {
                    return false;
                }
                remaining_replies += 1;
            }
        }

        match socket.read() {
            Ok(Message::Text(text)) => {
                let Ok(val) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let kind = val.get("type").and_then(Value::as_str);
                if kind == Some("app") {
                    link::engine::received(val["data"].to_string());
                } else if kind == Some("presence") {
                    if let Some(arr) = val.get("players").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(id) = item.as_str().and_then(parse_uuid) {
                                pending_online.insert(id);
                            }
                        }
                    }
                    if remaining_replies > 0 {
                        remaining_replies -= 1;
                        if remaining_replies == 0 {
                            badges::set_online(pending_online.clone());
                        }
                    }
                }
            }
            Ok(Message::Ping(data)) => {
                if socket.send(Message::Pong(data)).is_err() {
                    return false;
                }
            }
            Ok(Message::Close(_)) => return true,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_shows_only_the_verified_visible_account_before_roster_replies() {
        let ready = serde_json::json!({"type":"ready", "uuid":format_uuid(42)}).to_string();
        badges::configure(true, true, "ws://localhost");
        let epoch = badges::config().3;
        assert!(!accept_ready(&ready, 43, true, epoch));
        assert!(!accept_ready(r#"{"type":"ready"}"#, 42, true, epoch));
        assert!(accept_ready(&ready, 42, false, epoch));
        assert!(!badges::is_drift_player(42));
        assert!(accept_ready(&ready, 42, true, epoch));
        assert!(badges::is_drift_player(42));
        assert!(!badges::is_drift_player(43));
        badges::clear();
        badges::configure(true, false, "ws://localhost");
        assert!(accept_ready(&ready, 42, true, epoch));
        assert!(!badges::is_drift_player(42));
        badges::configure(false, false, "");
    }
}
