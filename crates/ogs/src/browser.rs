use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const LOOPBACK: &str = "127.0.0.1:8765";
pub(super) const REDIRECT_URI: &str = "http://127.0.0.1:8765/callback";
const AUTHORIZE: &str = "https://online-go.com/oauth2/authorize/";

pub(super) struct Grant {
    pub code: String,
    pub verifier: String,
}

fn nonce() -> Result<String, &'static str> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Cannot generate a secure OGS sign-in request.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn authorization_url(client: &str, state: &str, verifier: &str) -> Url {
    let challenge = digest::digest(&digest::SHA256, verifier.as_bytes());
    let mut url = Url::parse(AUTHORIZE).unwrap();
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", REDIRECT_URI),
        ("scope", "read write"),
        ("state", state),
        ("code_challenge", &URL_SAFE_NO_PAD.encode(challenge)),
        ("code_challenge_method", "S256"),
    ]);
    url
}

#[cfg(target_os = "macos")]
async fn open_browser(url: Url) -> Result<(), &'static str> {
    use std::process::Stdio;
    let status = tokio::process::Command::new("/usr/bin/open")
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await;
    if status.is_ok_and(|s| s.success()) {
        Ok(())
    } else {
        Err("Cannot open the default browser for OGS sign-in.")
    }
}

#[cfg(not(target_os = "macos"))]
async fn open_browser(_: Url) -> Result<(), &'static str> {
    Err("Browser sign-in is currently available only on macOS.")
}

#[derive(Debug, PartialEq)]
enum Callback {
    Ignore,
    Denied,
    Code(String),
}

fn parse_callback(line: &str, expected: &str) -> Callback {
    let Some(query) = line
        .strip_prefix("GET /callback?")
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
    else {
        return Callback::Ignore;
    };
    let mut url = Url::parse(REDIRECT_URI).unwrap();
    url.set_query(Some(query));
    let (mut code, mut state, mut denied) = (None, None, false);
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "state" if state.is_none() => state = Some(value),
            "code" if code.is_none() => code = Some(value),
            "error" if !denied => denied = true,
            "state" | "code" | "error" => return Callback::Ignore,
            _ => {}
        }
    }
    if state.as_deref() != Some(expected) {
        return Callback::Ignore;
    }
    match code {
        Some(code) if !denied && !code.is_empty() => Callback::Code(code.into_owned()),
        _ => Callback::Denied,
    }
}

async fn callback(mut stream: TcpStream, state: &str) -> std::io::Result<Callback> {
    // A browser may preconnect, or request a favicon. Only the registered
    // origin, path and this sign-in's state can complete the pending grant.
    let mut lines = BufReader::new((&mut stream).take(16 * 1024)).lines();
    let first = lines.next_line().await?.unwrap_or_default();
    let mut host = false;
    let result = loop {
        let Some(line) = lines.next_line().await? else {
            break Callback::Ignore;
        };
        if line.is_empty() {
            break if host {
                parse_callback(&first, state)
            } else {
                Callback::Ignore
            };
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("host")
        {
            if host || value.trim() != LOOPBACK {
                break Callback::Ignore;
            }
            host = true;
        }
    };
    let (status, body) = match result {
        Callback::Ignore => ("400 Bad Request", "Invalid sign-in callback."),
        Callback::Denied => ("200 OK", "OGS sign-in declined. You can close this tab."),
        Callback::Code(_) => (
            "200 OK",
            "Return to Goban to finish OGS sign-in. You can close this tab.",
        ),
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}"
    );
    // The user closing this tab does not invalidate an already delivered code.
    let _ = stream.write_all(reply.as_bytes()).await;
    Ok(result)
}

pub(super) async fn authorize(client: &str) -> Result<Grant, &'static str> {
    let listener = TcpListener::bind(LOOPBACK)
        .await
        .map_err(|_| "Cannot listen on 127.0.0.1:8765. Close other sign-in windows and retry.")?;
    let state = nonce()?;
    let verifier = nonce()?;
    timeout(Duration::from_secs(180), async {
        open_browser(authorization_url(client, &state, &verifier)).await?;
        loop {
            let (stream, _) = listener
                .accept()
                .await
                .map_err(|_| "Cannot receive the OGS sign-in callback.")?;
            match timeout(Duration::from_secs(3), callback(stream, &state)).await {
                Ok(Ok(Callback::Code(code))) => return Ok(Grant { code, verifier }),
                Ok(Ok(Callback::Denied)) => return Err("OGS sign-in was declined."),
                _ => continue,
            }
        }
    })
    .await
    .map_err(|_| "OGS sign-in timed out. Check that the registered callback URI matches exactly.")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636_appendix_b() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let url = authorization_url("a&b", "state", verifier);
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["client_id"], "a&b");
        assert_eq!(
            params["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(params["code_challenge_method"], "S256");
        assert!(!url.as_str().contains(verifier));
    }

    #[test]
    fn callback_binds_code_and_denial_to_exactly_one_state() {
        for target in [
            "/other?state=s&code=c",
            "/callback?code=c",
            "/callback?state=s&state=x&code=c",
            "/callback?state=s&code=x&code=y",
            "/callback?state=x&error=access_denied",
        ] {
            assert_eq!(
                parse_callback(&format!("GET {target} HTTP/1.1"), "s"),
                Callback::Ignore
            );
        }
        assert_eq!(
            parse_callback("GET /callback?state=s&error=access_denied HTTP/1.1", "s"),
            Callback::Denied
        );
        assert_eq!(
            parse_callback("GET /callback?code=a%2Bb&state=s HTTP/1.1", "s"),
            Callback::Code("a+b".into())
        );
    }
}
