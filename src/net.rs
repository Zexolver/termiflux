//! Requests made for the screen (a channel's history, sending a message), on a thread of their
//! own so the screen never waits.

use std::sync::mpsc::{Receiver, Sender};

use serde_json::{Value, json};

use crate::api::Api;

pub enum Job {
    /// The latest messages of a channel.
    History(String),
    /// Sends `content` to a channel (answering message `reply`, if given); `nonce` matches it
    /// to its echo from the gateway.
    Send {
        channel: String,
        content: String,
        nonce: String,
        reply: Option<String>,
    },
    Edit {
        channel: String,
        message: String,
        content: String,
    },
    Delete {
        channel: String,
        message: String,
    },
    /// Tells Fluxer you've read `channel` up to `message`.
    Ack {
        channel: String,
        message: String,
    },
    /// Someone's profile (bio, pronouns…), for the side panel.
    Profile(String),
    /// Changes your account: PATCH `path` with `body`; `what` says it when done.
    Update {
        path: String,
        body: Value,
        what: String,
    },
    /// A picture, for drawing it (see `config::Pictures`).
    Picture(String),
}

pub enum Done {
    History(String, Result<Value, String>),
    Sent {
        channel: String,
        nonce: String,
        error: Option<String>,
    },
    /// An edit, delete or ack that failed: why.
    Failed(String),
    Profile(String, Result<Value, String>),
    /// An account change went through: what it was, and Fluxer's answer.
    Updated(String, Value),
    Picture(String, Result<Vec<u8>, String>),
}

/// Starts the worker; jobs go in through the returned sender.
pub fn start(token: String, tell: Sender<Done>) -> Sender<Job> {
    let (jobs, inbox): (Sender<Job>, Receiver<Job>) = std::sync::mpsc::channel();
    // Pictures come on a thread of their own, so a big one never holds up a message.
    let (picture_jobs, picture_inbox) = std::sync::mpsc::channel::<String>();
    let picture_tell = tell.clone();
    std::thread::spawn(move || {
        let agent = picture_agent();
        for url in picture_inbox {
            let bytes = fetch_picture(&agent, &url);
            if picture_tell.send(Done::Picture(url, bytes)).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || {
        let api = Api::new(Some(token));
        for job in inbox {
            let done = match job {
                Job::History(channel) => {
                    let answer = api.get(&format!("/channels/{channel}/messages?limit=50")).map_err(|e| e.to_string());
                    Done::History(channel, answer)
                }
                Job::Send { channel, content, nonce, reply } => {
                    let mut body = json!({ "content": content, "nonce": nonce });
                    if let Some(reply) = reply {
                        body["message_reference"] = json!({ "message_id": reply, "channel_id": channel });
                    }
                    let answer = api.post(&format!("/channels/{channel}/messages"), &body);
                    Done::Sent { channel, nonce, error: answer.err().map(|e| e.to_string()) }
                }
                Job::Edit { channel, message, content } => {
                    match api.patch(&format!("/channels/{channel}/messages/{message}"), &json!({ "content": content }))
                    {
                        Ok(_) => continue,
                        Err(e) => Done::Failed(format!("Not edited: {e}")),
                    }
                }
                Job::Delete { channel, message } => {
                    match api.delete(&format!("/channels/{channel}/messages/{message}")) {
                        Ok(_) => continue,
                        Err(e) => Done::Failed(format!("Not deleted: {e}")),
                    }
                }
                Job::Ack { channel, message } => {
                    let body = json!({ "read_states": [{ "channel_id": channel, "message_id": message }] });
                    match api.post("/read-states/ack", &body) {
                        Ok(_) => continue,
                        // (Read-only testing: marking read isn't sent; that's fine.)
                        Err(_) if crate::api::read_only() => continue,
                        Err(e) => Done::Failed(format!("Couldn't mark it read: {e}")),
                    }
                }
                Job::Update { path, body, what } => match api.patch(&path, &body) {
                    Ok(answer) => Done::Updated(what, answer),
                    Err(e) => Done::Failed(format!("Couldn't change {what}: {e}")),
                },
                Job::Profile(user) => {
                    Done::Profile(user.clone(), api.get(&format!("/users/{user}/profile")).map_err(|e| e.to_string()))
                }
                Job::Picture(url) => {
                    let _ = picture_jobs.send(url);
                    continue;
                }
            };
            if tell.send(done).is_err() {
                return;
            }
        }
    });
    jobs
}

fn picture_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("termiflux/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .new_agent()
}

/// A picture's bytes (at most 20 MB).
fn fetch_picture(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut answer = agent.get(url).call().map_err(|e| e.to_string())?;
    answer.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}
