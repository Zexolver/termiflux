//! Fluxer's bot check: an ALTCHA proof of work. The server hands out a challenge (a nonce, a
//! salt, a cost and a key prefix); the answer is the counter for which PBKDF2 of the nonce and
//! the counter, salted, starts with the prefix. Worked out on every core but one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use base64::Engine as _;
use serde_json::{Value, json};

/// The challenge, as the server sends it (`altcha_challenge`): `{parameters, signature}`.
pub struct Challenge {
    pub parameters: Value,
    pub signature: String,
}

impl Challenge {
    /// From an error answer that asks for the check (`CAPTCHA_REQUIRED`, `INVALID_CAPTCHA`).
    pub fn from_error(body: &Value) -> Option<Challenge> {
        let code = body.get("code")?.as_str()?;
        if !matches!(code, "CAPTCHA_REQUIRED" | "INVALID_CAPTCHA")
            || body.get("captcha_provider")?.as_str()? != "altcha"
        {
            return None;
        }
        let challenge = body.get("altcha_challenge")?;
        Some(Challenge {
            parameters: challenge.get("parameters")?.clone(),
            signature: challenge.get("signature")?.as_str()?.to_owned(),
        })
    }
}

/// The token to send back (header `X-Captcha-Token`), or why there is none.
pub fn solve(challenge: &Challenge) -> Result<String, String> {
    let p = &challenge.parameters;
    let text = |key: &str| p.get(key).and_then(Value::as_str).ok_or(format!("the challenge has no {key}"));
    let algorithm = text("algorithm")?.to_owned();
    let nonce = hex(text("nonce")?)?;
    let salt = hex(text("salt")?)?;
    let prefix = text("keyPrefix")?.to_ascii_lowercase();
    let cost = p.get("cost").and_then(Value::as_u64).ok_or("the challenge has no cost")? as u32;
    let key_length = p.get("keyLength").and_then(Value::as_u64).unwrap_or(32) as usize;
    if prefix.is_empty() || prefix.len() > key_length * 2 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the challenge's key prefix makes no sense".into());
    }
    if !matches!(algorithm.as_str(), "PBKDF2/SHA-256" | "PBKDF2/SHA-384" | "PBKDF2/SHA-512") {
        return Err(format!("unknown kind of check: {algorithm}"));
    }
    let started = Instant::now();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 8);
    let found = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..threads)
        .map(|start| {
            let (nonce, salt, prefix, algorithm, found) =
                (nonce.clone(), salt.clone(), prefix.clone(), algorithm.clone(), found.clone());
            std::thread::spawn(move || {
                let mut input = nonce.clone();
                input.extend_from_slice(&[0; 4]);
                let mut key = vec![0u8; key_length];
                let mut counter = start as u32;
                while !found.load(Ordering::Relaxed) {
                    input[nonce.len()..].copy_from_slice(&counter.to_be_bytes());
                    derive(&algorithm, &input, &salt, cost, &mut key);
                    let derived = to_hex(&key);
                    if derived.starts_with(&prefix) {
                        found.store(true, Ordering::Relaxed);
                        return Some((counter, derived));
                    }
                    counter = counter.checked_add(threads as u32)?;
                }
                None
            })
        })
        .collect();
    let answer = workers.into_iter().filter_map(|w| w.join().ok().flatten()).min_by_key(|(c, _)| *c);
    let (counter, derived_key) = answer.ok_or("no answer to the check")?;
    let time = (started.elapsed().as_secs_f64() * 10_000.0).floor() / 10.0;
    let token = json!({
        "challenge": { "parameters": challenge.parameters, "signature": challenge.signature },
        "solution": { "counter": counter, "derivedKey": derived_key, "time": time },
    });
    Ok(base64::engine::general_purpose::STANDARD.encode(token.to_string()))
}

fn derive(algorithm: &str, password: &[u8], salt: &[u8], rounds: u32, out: &mut [u8]) {
    match algorithm {
        "PBKDF2/SHA-384" => pbkdf2::pbkdf2_hmac::<sha2::Sha384>(password, salt, rounds, out),
        "PBKDF2/SHA-512" => pbkdf2::pbkdf2_hmac::<sha2::Sha512>(password, salt, rounds, out),
        _ => pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password, salt, rounds, out),
    }
}

fn hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err("odd-length hex in the challenge".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "bad hex in the challenge".to_owned()))
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solved_check_holds_a_key_that_starts_as_asked() {
        let challenge = Challenge {
            parameters: json!({ "algorithm": "PBKDF2/SHA-256", "nonce": "0a0b0c", "salt": "d1d2", "cost": 10, "keyLength": 32, "keyPrefix": "00" }),
            signature: "sig".into(),
        };
        let token = solve(&challenge).unwrap();
        let decoded: Value =
            serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(token).unwrap()).unwrap();
        assert_eq!(decoded["challenge"]["signature"], "sig");
        let counter = decoded["solution"]["counter"].as_u64().unwrap() as u32;
        let mut input = vec![0x0a, 0x0b, 0x0c];
        input.extend_from_slice(&counter.to_be_bytes());
        let mut key = [0u8; 32];
        derive("PBKDF2/SHA-256", &input, &[0xd1, 0xd2], 10, &mut key);
        assert_eq!(decoded["solution"]["derivedKey"], to_hex(&key));
        assert!(to_hex(&key).starts_with("00"));
    }

    #[test]
    fn only_an_altcha_request_is_a_challenge() {
        let asked = json!({ "code": "CAPTCHA_REQUIRED", "captcha_provider": "altcha", "altcha_challenge": { "parameters": {}, "signature": "s" } });
        assert!(Challenge::from_error(&asked).is_some());
        assert!(Challenge::from_error(&json!({ "code": "INVALID_FORM_BODY" })).is_none());
    }
}
