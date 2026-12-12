//! Fluxer's HTTP API.

use serde_json::Value;

use crate::captcha;

/// Where Fluxer's API is.
pub const API: &str = "https://fluxer.com/api/v1";

/// What went wrong with a request.
#[derive(Debug)]
pub enum Error {
    /// The server said no: its code (`INVALID_FORM_BODY`…) and message.
    Refused { status: u16, code: String, message: String },
    /// The request didn't get an answer (no network, …).
    Network(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused { message, code, .. } if !message.is_empty() => write!(f, "{message} ({code})"),
            Error::Refused { status, code, .. } => write!(f, "refused: {code} ({status})"),
            Error::Network(e) => write!(f, "{e}"),
        }
    }
}

/// `TERMIFLUX_READ_ONLY`: send Fluxer nothing but reads (for looking at an account while
/// testing, with no chance of posting, reacting or marking anything read).
pub fn read_only() -> bool {
    std::env::var_os("TERMIFLUX_READ_ONLY").is_some_and(|v| !v.is_empty())
}

pub struct Api {
    agent: ureq::Agent,
    pub token: Option<String>,
    /// Told when a request has to pass the bot check first (it takes a few seconds).
    pub on_check: Option<Box<dyn Fn() + Send>>,
}

impl Api {
    pub fn new(token: Option<String>) -> Api {
        // (Once per process; later calls find it there.) *ring* lacks post-quantum key exchange,
        // hence the deprecation; the alternative (aws-lc) needs a C toolchain on every target.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent(concat!("termiflux/", env!("CARGO_PKG_VERSION")))
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .new_agent();
        Api { agent, token, on_check: None }
    }

    pub fn get(&self, path: &str) -> Result<Value, Error> {
        self.send("GET", path, None)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value, Error> {
        self.send("POST", path, Some(body))
    }

    pub fn patch(&self, path: &str, body: &Value) -> Result<Value, Error> {
        self.send("PATCH", path, Some(body))
    }

    pub fn delete(&self, path: &str) -> Result<Value, Error> {
        self.send("DELETE", path, None)
    }

    /// Sends a request; if the server asks for the bot check, does it and sends it again.
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, Error> {
        if method != "GET" && read_only() && !path.starts_with("/auth/") {
            return Err(Error::Network(format!("not sent: read-only ({method} {path})")));
        }
        let mut captcha_token: Option<String> = None;
        for _ in 0..3 {
            let (status, answer) = self.once(method, path, body, captcha_token.as_deref())?;
            if (200..300).contains(&status) {
                return Ok(answer);
            }
            if status == 400
                && let Some(challenge) = captcha::Challenge::from_error(&answer)
            {
                if let Some(tell) = &self.on_check {
                    tell();
                }
                captcha_token = Some(captcha::solve(&challenge).map_err(Error::Network)?);
                continue;
            }
            let field = |k: &str| answer.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
            // A form's refusal says what is wrong with which field: that is the message.
            let detail = answer
                .get("errors")
                .and_then(Value::as_array)
                .map(|errors| {
                    errors.iter().filter_map(|e| e.get("message").and_then(Value::as_str)).collect::<Vec<_>>().join(" ")
                })
                .filter(|m| !m.is_empty());
            return Err(Error::Refused {
                status,
                code: field("code"),
                message: detail.unwrap_or_else(|| field("message")),
            });
        }
        Err(Error::Network("the bot check kept failing".into()))
    }

    fn headers<B>(&self, mut req: ureq::RequestBuilder<B>, captcha: Option<&str>) -> ureq::RequestBuilder<B> {
        if let Some(token) = &self.token {
            req = req.header("Authorization", token);
        }
        if let Some(captcha) = captcha {
            req = req.header("X-Captcha-Token", captcha);
        }
        req
    }

    fn once(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        captcha: Option<&str>,
    ) -> Result<(u16, Value), Error> {
        let url = format!("{API}{path}");
        let answer = match (method, body) {
            ("GET", _) => self.headers(self.agent.get(&url), captcha).call(),
            ("DELETE", _) => self.headers(self.agent.delete(&url), captcha).call(),
            ("PATCH", Some(body)) => self.headers(self.agent.patch(&url), captcha).send_json(body),
            (_, Some(body)) => self.headers(self.agent.post(&url), captcha).send_json(body),
            (_, None) => self.headers(self.agent.post(&url), captcha).send_empty(),
        };
        let mut answer = answer.map_err(|e| Error::Network(e.to_string()))?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().read_to_string().map_err(|e| Error::Network(e.to_string()))?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }
}
