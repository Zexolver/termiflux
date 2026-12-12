//! Fluxer's gateway: the WebSocket that delivers what happens live (READY with everything at
//! the start, then new messages, edits, typing…). Runs on a thread of its own and hands each
//! event to the screen; reconnects when the connection drops.

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::Message;

pub const GATEWAY: &str = "wss://gateway.fluxer.com/?v=1&encoding=json&compress=none";

pub enum Event {
    /// Connected and identified: the event's data (servers, channels, DMs, settings…).
    Ready(Value),
    /// Any other dispatch: its name (`MESSAGE_CREATE`…) and data.
    Dispatch(String, Value),
    /// The connection is down for now (why), and will be tried again.
    Lost(String),
    /// The token isn't accepted any more: signed out.
    SignedOut,
}

type Socket = tungstenite::WebSocket<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>;

/// Starts the gateway thread for `token`; events go to `tell` until it hangs up. Payloads
/// sent into the returned sender go to the gateway (asking for a member list, …).
pub fn start(token: String, tell: Sender<Event>) -> Sender<Value> {
    let (out, outbox) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let mut wait = Duration::from_secs(1);
        loop {
            match session(&token, &tell, &outbox) {
                Ok(()) => return, // the screen is gone
                Err(Stop::SignedOut) => {
                    let _ = tell.send(Event::SignedOut);
                    return;
                }
                Err(Stop::Lost(why)) => {
                    if tell.send(Event::Lost(why)).is_err() {
                        return;
                    }
                }
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_secs(60));
        }
    });
    out
}

enum Stop {
    Lost(String),
    SignedOut,
}

fn connect() -> Result<Socket, String> {
    let url: tungstenite::http::Uri = GATEWAY.parse().map_err(|e| format!("{e}"))?;
    let host = url.host().ok_or("no host")?.to_owned();
    let tcp = TcpStream::connect((host.as_str(), 443)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_millis(250))).map_err(|e| e.to_string())?;
    #[allow(deprecated)] // (see `api::Api::new`)
    let _ = rustls::crypto::ring::default_provider().install_default();
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host).map_err(|e| e.to_string())?;
    let tls = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let stream = rustls::StreamOwned::new(tls, tcp);
    // (The handshake reads with the short timeout above: retried until it's done.)
    let mut attempt = tungstenite::client(GATEWAY, stream);
    let started = Instant::now();
    loop {
        match attempt {
            Ok((socket, _)) => return Ok(socket),
            Err(tungstenite::HandshakeError::Interrupted(mid)) if started.elapsed() < Duration::from_secs(20) => {
                attempt = mid.handshake();
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// One connection, from HELLO until it drops. `Ok` when the screen stopped listening.
fn session(token: &str, tell: &Sender<Event>, outbox: &std::sync::mpsc::Receiver<Value>) -> Result<(), Stop> {
    let mut socket = connect().map_err(Stop::Lost)?;
    let lost = |e: tungstenite::Error| Stop::Lost(e.to_string());
    let mut heartbeat = Duration::from_secs(40);
    let mut last_beat = Instant::now();
    let mut seq: Option<u64> = None;
    let mut acked = true;
    let mut identified = false;
    loop {
        // What the screen asked to send (once identified; asked before that, it waits).
        while identified && let Ok(payload) = outbox.try_recv() {
            socket.send(Message::text(payload.to_string())).map_err(lost)?;
        }
        if last_beat.elapsed() >= heartbeat {
            if !acked {
                return Err(Stop::Lost("the gateway stopped answering".into()));
            }
            socket.send(Message::text(json!({ "op": 1, "d": seq }).to_string())).map_err(lost)?;
            last_beat = Instant::now();
            acked = false;
        }
        let message = match socket.read() {
            Ok(m) => m,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                continue;
            }
            Err(e) => return Err(lost(e)),
        };
        let text = match message {
            Message::Text(t) => t.to_string(),
            Message::Close(frame) => {
                let code = frame.as_ref().map(|f| u16::from(f.code)).unwrap_or(0);
                // 4004: authentication failed.
                return Err(if code == 4004 { Stop::SignedOut } else { Stop::Lost(format!("closed ({code})")) });
            }
            _ => continue,
        };
        let Ok(payload) = serde_json::from_str::<Value>(&text) else { continue };
        if let Some(s) = payload.get("s").and_then(Value::as_u64) {
            seq = Some(s);
        }
        match payload.get("op").and_then(Value::as_u64) {
            // HELLO: how often to beat; then who we are.
            Some(10) => {
                let ms = payload["d"]["heartbeat_interval"].as_u64().unwrap_or(40_000);
                heartbeat = Duration::from_millis(ms);
                last_beat = Instant::now();
                let identify = json!({
                    "op": 2,
                    "d": {
                        "token": token,
                        "properties": {
                            "os": std::env::consts::OS,
                            "browser": "termiflux",
                            "browser_version": env!("CARGO_PKG_VERSION"),
                            "device": "terminal",
                        },
                        "flags": 0,
                    }
                });
                socket.send(Message::text(identify.to_string())).map_err(lost)?;
            }
            Some(11) => acked = true,
            // The server asks for a beat now.
            Some(1) => {
                socket.send(Message::text(json!({ "op": 1, "d": seq }).to_string())).map_err(lost)?;
            }
            // Reconnect, or the session is no good.
            Some(7) => return Err(Stop::Lost("the gateway asked to reconnect".into())),
            Some(9) => return Err(Stop::Lost("the gateway session ended".into())),
            Some(0) => {
                let name = payload.get("t").and_then(Value::as_str).unwrap_or("").to_owned();
                let data = payload.get("d").cloned().unwrap_or(Value::Null);
                identified |= name == "READY";
                let event = if name == "READY" { Event::Ready(data) } else { Event::Dispatch(name, data) };
                if tell.send(event).is_err() {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}
