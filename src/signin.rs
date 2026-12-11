//! Signing in: email (or username) and password, then a code from an authenticator app if
//! the account asks for one. Runs off the screen's thread; what happens comes back as
//! [`Progress`].

use std::sync::mpsc::Sender;

use serde_json::{Value, json};

use crate::api::{Api, Error};
use crate::session::Session;

pub enum Progress {
    /// Fluxer asked for its bot check first: a few seconds of work.
    Checking,
    /// The account has two-factor sign-in: a code is needed, sent with this ticket.
    NeedsCode {
        ticket: String,
    },
    /// Signed in, as this name.
    Done {
        session: Session,
        name: String,
    },
    Failed(String),
}

/// Signs in with `login` (an email address, or a username on instances that use those).
pub fn start(login: String, password: String, tell: Sender<Progress>) {
    std::thread::spawn(move || {
        let mut api = Api::new(None);
        let checking = tell.clone();
        api.on_check = Some(Box::new(move || {
            let _ = checking.send(Progress::Checking);
        }));
        let key = if login.contains('@') { "email" } else { "login" };
        let answer = api.post("/auth/login", &json!({ key: login, "password": password }));
        let _ = tell.send(finish(api, answer));
    });
}

/// Finishes a two-factor sign-in with the code from the authenticator app.
pub fn code(ticket: String, code: String, tell: Sender<Progress>) {
    std::thread::spawn(move || {
        let api = Api::new(None);
        let answer = api.post("/auth/login/mfa/totp", &json!({ "code": code.trim(), "ticket": ticket }));
        let _ = tell.send(finish(api, answer));
    });
}

fn finish(mut api: Api, answer: Result<Value, Error>) -> Progress {
    let answer = match answer {
        Ok(answer) => answer,
        Err(Error::Refused { code, message, .. }) => return Progress::Failed(explain(&code, &message)),
        Err(e) => return Progress::Failed(format!("Couldn't reach Fluxer: {e}")),
    };
    if answer.get("mfa").and_then(Value::as_bool) == Some(true) {
        let ticket = answer.get("ticket").and_then(Value::as_str).unwrap_or("").to_owned();
        let totp = answer.get("totp").and_then(Value::as_bool).unwrap_or(false);
        if !totp {
            return Progress::Failed(
                "This account signs in with a security key or backup codes, which termiflux can't do yet.".into(),
            );
        }
        return Progress::NeedsCode { ticket };
    }
    let (Some(token), Some(user_id)) =
        (answer.get("token").and_then(Value::as_str), answer.get("user_id").and_then(Value::as_str))
    else {
        return Progress::Failed("Fluxer's answer had no session in it.".into());
    };
    let session = Session { token: token.to_owned(), user_id: user_id.to_owned() };
    api.token = Some(session.token.clone());
    let name = api
        .get("/users/@me")
        .ok()
        .and_then(|me| {
            me.get("global_name")
                .and_then(Value::as_str)
                .or(me.get("username").and_then(Value::as_str))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "you".to_owned());
    Progress::Done { session, name }
}

/// What a refusal means, said plainly.
fn explain(code: &str, message: &str) -> String {
    match code {
        "INVALID_FORM_BODY" if message.is_empty() => "Check your email and password.".into(),
        "IP_AUTHORIZATION_REQUIRED" => {
            "Fluxer sent you an email to confirm this new place you're signing in from. Confirm it, then sign in again."
                .into()
        }
        _ if !message.is_empty() => message.to_owned(),
        _ => format!("Fluxer refused ({code})."),
    }
}
