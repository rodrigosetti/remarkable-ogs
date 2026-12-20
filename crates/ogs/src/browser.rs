use std::{
    net::{Ipv4Addr, UdpSocket},
    time::Duration,
};

use crate::{Event, Request};
use qrcode::{Color, QrCode};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc::{Receiver, Sender},
    time::timeout,
};

const PORT: u16 = 8765;
const AUTHORIZE: &str = "https://online-go.com/oauth2/authorize/";

pub(super) struct Grant {
    pub code: String,
    pub verifier: String,
    pub redirect: String,
}

fn nonce() -> Result<String, &'static str> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Cannot generate a secure OGS sign-in request.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn authorization_url(client: &str, redirect: &str, state: &str, verifier: &str) -> Url {
    let challenge = digest::digest(&digest::SHA256, verifier.as_bytes());
    let mut url = Url::parse(AUTHORIZE).unwrap();
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", redirect),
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
    let mut params = Url::parse(AUTHORIZE).unwrap();
    params.set_query(Some(query));
    let (mut code, mut state, mut denied) = (None, None, false);
    for (key, value) in params.query_pairs() {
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

async fn callback(
    mut stream: TcpStream,
    authority: &str,
    state: &str,
) -> std::io::Result<Callback> {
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
            if host || value.trim() != authority {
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

fn lan_ip() -> Result<Ipv4Addr, &'static str> {
    // UDP connect selects the default route without sending a packet. Never
    // expose the HTTP callback on a public address or a wildcard listener.
    let address = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|socket| {
        socket.connect((Ipv4Addr::new(1, 1, 1, 1), 443))?;
        socket.local_addr()
    });
    match address.map(|addr| addr.ip()) {
        Ok(std::net::IpAddr::V4(ip)) if ip.is_private() => Ok(ip),
        _ => Err("Connect to a trusted private Wi-Fi network and try again."),
    }
}

fn qr_modules(url: &Url) -> Result<String, &'static str> {
    let qr = QrCode::new(url.as_str().as_bytes()).map_err(|_| "OGS sign-in link too long.")?;
    Ok(qr
        .into_colors()
        .into_iter()
        .map(|c| if c == Color::Dark { '1' } else { '0' })
        .collect())
}

pub(super) async fn authorize(
    client: &str,
    phone: bool,
    tx: &Sender<Event>,
    rx: &mut Receiver<Request>,
) -> Result<Grant, &'static str> {
    let ip = if phone {
        lan_ip()?
    } else {
        Ipv4Addr::LOCALHOST
    };
    let listener = TcpListener::bind((ip, PORT))
        .await
        .map_err(|_| "Cannot listen on port 8765. Close other sign-in windows and retry.")?;
    let authority = format!("{ip}:{PORT}");
    let redirect = format!("http://{authority}/callback");
    let state = nonce()?;
    let verifier = nonce()?;
    let url = authorization_url(client, &redirect, &state, &verifier);
    timeout(Duration::from_secs(if phone { 300 } else { 180 }), async {
        if phone {
            tx.send(Event::Pairing { callback: redirect.clone(), modules: qr_modules(&url)? })
                .await.map_err(|_| "Sign-in canceled.")?;
        } else {
            #[cfg(target_os = "macos")]
            open_browser(url).await?;
        }
        loop {
            let result = tokio::select! {
                biased;
                request = rx.recv() => match request {
                    None | Some(Request::CancelLogin) => return Err("Sign-in canceled."),
                    _ => continue,
                },
                result = async {
                    let (stream, _) = listener.accept().await.map_err(|_| "Cannot receive the OGS sign-in callback.")?;
                    Ok::<_, &'static str>(timeout(Duration::from_secs(3), callback(stream, &authority, &state)).await)
                } => result?,
            };
            match result {
                Ok(Ok(Callback::Code(code))) => {
                    tx.send(Event::Authorizing).await.map_err(|_| "Sign-in canceled.")?;
                    return Ok(Grant { code, verifier, redirect });
                }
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
        let url = authorization_url("a&b", "http://127.0.0.1:8765/callback", "state", verifier);
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["client_id"], "a&b");
        assert_eq!(
            params["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(params["code_challenge_method"], "S256");
        assert!(!url.as_str().contains(verifier));
    }

    #[tokio::test]
    async fn phone_callback_requires_registered_address_and_matching_state() {
        let host = "192.168.1.23:8765";
        let redirect = format!("http://{host}/callback");
        let url = authorization_url("client", &redirect, "state", "private-verifier");
        assert_eq!(
            url.query_pairs()
                .find(|(k, _)| k == "redirect_uri")
                .unwrap()
                .1,
            redirect
        );
        assert!(!url.as_str().contains("private-verifier"));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for (authority, state, expected) in [
            ("localhost:8765", "state", Callback::Ignore),
            (host, "wrong", Callback::Ignore),
            (host, "state", Callback::Code("once".into())),
        ] {
            let mut client = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            let request = format!(
                "GET /callback?state={state}&code=once HTTP/1.1\r\nHost: {authority}\r\n\r\n"
            );
            client.write_all(request.as_bytes()).await.unwrap();
            assert_eq!(
                callback(listener.accept().await.unwrap().0, host, "state")
                    .await
                    .unwrap(),
                expected
            );
            let mut reply = String::new();
            client.read_to_string(&mut reply).await.unwrap();
            assert!(!reply.contains("once"));
        }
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
