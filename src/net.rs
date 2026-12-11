//! Requests made for the screen (a channel's history, sending a message), on a thread of their
//! own so the screen never waits.

use std::sync::mpsc::{Receiver, Sender};

use serde_json::{Value, json};

use crate::api::Api;

pub enum Job {
    /// The latest messages of a channel.
    History(String),
    /// Sends `content` to a channel; `nonce` matches it to its echo from the gateway.
    Send { channel: String, content: String, nonce: String },
    /// A picture, for drawing it (see `config::Pictures`).
    Picture(String),
}

pub enum Done {
    History(String, Result<Value, String>),
    Sent { channel: String, nonce: String, error: Option<String> },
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
                Job::Send { channel, content, nonce } => {
                    let answer = api
                        .post(&format!("/channels/{channel}/messages"), &json!({ "content": content, "nonce": nonce }));
                    Done::Sent { channel, nonce, error: answer.err().map(|e| e.to_string()) }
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
