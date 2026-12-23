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
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc::{Receiver, Sender},
    time::timeout,
};

const PORT: u16 = 8765;
const CALLBACK_HEAD_LIMIT: usize = 16 * 1024;
const AUTHORIZE: &str = "https://online-go.com/oauth2/authorize/";
const PHONE_REDIRECT: &str = "https://rodrigosetti.github.io/remarkable-ogs/";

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

fn sign_in_urls(client: &str, ip: Ipv4Addr, state: &str, verifier: &str) -> (Url, String) {
    let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
    let common = [
        ("client_id", client),
        ("state", state),
        ("code_challenge", challenge.as_str()),
    ];
    if ip.is_loopback() {
        let redirect = format!("http://{ip}:{PORT}/callback");
        let mut url = Url::parse(AUTHORIZE).unwrap();
        url.query_pairs_mut().extend_pairs(common).extend_pairs([
            ("response_type", "code"),
            ("redirect_uri", redirect.as_str()),
            ("scope", "read write"),
            ("code_challenge_method", "S256"),
        ]);
        (url, redirect)
    } else {
        // The phone remembers the LAN destination in this tab. Neither the IP
        // nor the pairing parameters go to GitHub in the initial HTTP request.
        let mut url = Url::parse(PHONE_REDIRECT).unwrap();
        url.query_pairs_mut()
            .extend_pairs(common)
            .append_pair("ip", &ip.to_string());
        let fragment = url.query().unwrap().to_owned();
        url.set_query(None);
        url.set_fragment(Some(&fragment));
        (url, PHONE_REDIRECT.into())
    }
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

fn parse_callback(query: &str, expected: &str) -> Callback {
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

fn parse_head(head: &[u8], authority: &str, state: &str) -> Callback {
    // httparse tolerates leading blank lines; the callback requires GET first.
    if !head.starts_with(b"GET ") {
        return Callback::Ignore;
    }

    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    let mut extra;
    let status = match request.parse(head) {
        Err(httparse::Error::TooManyHeaders) => {
            // Each header takes at least three bytes (`a:\n`). Keep the
            // existing byte limit without imposing a separate header count limit.
            extra = vec![httparse::EMPTY_HEADER; head.len() / 3];
            request = httparse::Request::new(&mut extra);
            request.parse(head)
        }
        status => status,
    };
    if !matches!(status, Ok(httparse::Status::Complete(_)))
        || request.method != Some("GET")
        || request.version != Some(1)
    {
        return Callback::Ignore;
    }
    let Some(query) = request
        .path
        .and_then(|path| path.strip_prefix("/callback?"))
    else {
        return Callback::Ignore;
    };
    let mut hosts = request
        .headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case("host"));
    if hosts.next().map(|header| header.value) != Some(authority.as_bytes())
        || hosts.next().is_some()
    {
        return Callback::Ignore;
    }
    parse_callback(query, state)
}

async fn read_callback(
    stream: &mut TcpStream,
    authority: &str,
    state: &str,
) -> std::io::Result<Callback> {
    let mut head = vec![0; CALLBACK_HEAD_LIMIT];
    let mut used: usize = 0;
    while used < head.len() {
        let read = stream.read(&mut head[used..]).await?;
        if read == 0 {
            break;
        }
        // Find the empty line (CRLF or LF), retaining enough overlap for a
        // split terminator. Parse once, without inspecting any following body.
        let start = used.saturating_sub(2);
        let end = used + read;
        for i in start..end {
            if head[start..=i].ends_with(b"\n\r\n") || head[start..=i].ends_with(b"\n\n") {
                return Ok(parse_head(&head[..=i], authority, state));
            }
        }
        used = end;
    }
    Ok(Callback::Ignore)
}

async fn callback(
    mut stream: TcpStream,
    authority: &str,
    state: &str,
) -> std::io::Result<Callback> {
    // Preconnects and unrelated requests must not complete a pending grant.
    let result = read_callback(&mut stream, authority, state).await?;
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
    let state = nonce()?;
    let verifier = nonce()?;
    let (url, redirect) = sign_in_urls(client, ip, &state, &verifier);
    timeout(Duration::from_secs(if phone { 300 } else { 180 }), async {
        if phone {
            tx.send(Event::Pairing { callback: format!("http://{authority}/callback"), modules: qr_modules(&url)? })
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
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| {
        if phone {
            "Pairing timed out. Use the same Wi-Fi and tap Return to Goban on your phone."
        } else {
            "OGS sign-in timed out. Check that the registered callback URI matches exactly."
        }
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636_appendix_b() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let (url, redirect) = sign_in_urls("a&b", Ipv4Addr::LOCALHOST, "state", verifier);
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(redirect, "http://127.0.0.1:8765/callback");
        assert_eq!(params["redirect_uri"], redirect);
        assert_eq!(params["client_id"], "a&b");
        assert_eq!(
            params["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(params["code_challenge_method"], "S256");
        assert!(!url.as_str().contains(verifier));
    }

    #[test]
    fn phone_keeps_lan_address_in_fragment_and_reuses_pages_redirect_across_networks() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        for ip in ["192.168.1.23", "10.0.0.2", "172.16.0.3"] {
            let (mut url, redirect) = sign_in_urls("a&b", ip.parse().unwrap(), "state", verifier);
            assert_eq!(redirect, "https://rodrigosetti.github.io/remarkable-ogs/");
            assert!(!url.as_str().contains(verifier));
            let fragment = url.fragment().unwrap().to_owned();
            url.set_fragment(None);
            assert_eq!(url.as_str(), redirect);
            url.set_query(Some(&fragment));
            let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(fields["ip"], ip);
            assert_eq!(fields["state"], "state");
            assert_eq!(fields["client_id"], "a&b");
            assert_eq!(
                fields["code_challenge"],
                "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
            );
        }
    }

    #[tokio::test]
    async fn phone_callback_requires_local_address_and_matching_state() {
        let host = "192.168.1.23:8765";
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
        for query in [
            "code=c",
            "state=s&st%61te=x&code=c",
            "state=s&code=x&code=y",
            "state=x&error=access_denied",
            "state=s&error=a&error=b",
        ] {
            assert_eq!(parse_callback(query, "s"), Callback::Ignore);
        }
        for query in ["state=s&error=access_denied&code=c", "state=s&code="] {
            assert_eq!(parse_callback(query, "s"), Callback::Denied);
        }
        assert_eq!(
            parse_callback("code=a%2Bb&state=s", "s"),
            Callback::Code("a+b".into())
        );
    }

    #[tokio::test]
    async fn callback_requires_a_complete_bounded_http_head() {
        const HOST: &str = "127.0.0.1:8765";
        const START: &str = "GET /callback?state=s&code=synthetic-code HTTP/1.1\r\n";
        let normal = format!("{START}hOsT:\t{HOST} \r\n");
        let padding = format!("{normal}X-Pad: ");
        let exact = format!(
            "{padding}{}\r\n\r\n",
            "x".repeat(CALLBACK_HEAD_LIMIT - padding.len() - 4)
        );
        let oversized = format!(
            "{padding}{}\r\n\r\n",
            "x".repeat(CALLBACK_HEAD_LIMIT - padding.len() - 3)
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for (head, expected) in [
            (
                format!("{normal}\r\n"),
                Callback::Code("synthetic-code".into()),
            ),
            (exact, Callback::Code("synthetic-code".into())),
            (
                format!("{normal}{}\r\n", "X:\r\n".repeat(64)),
                Callback::Code("synthetic-code".into()),
            ),
            (oversized, Callback::Ignore),
            (normal.clone(), Callback::Ignore),
            (String::new(), Callback::Ignore),
            (format!("{normal}Not a header\r\n\r\n"), Callback::Ignore),
            (format!("{normal}Host: {HOST}\r\n\r\n"), Callback::Ignore),
            (format!("{START}X: no-host\r\n\r\n"), Callback::Ignore),
            (
                format!("{normal}\r\n").replace("/callback?", "/callback/?"),
                Callback::Ignore,
            ),
            (
                format!("{normal}\r\n").replace("HTTP/1.1", "HTTP/1.0"),
                Callback::Ignore,
            ),
            (
                format!("{normal}\r\n").replace("GET ", "POST "),
                Callback::Ignore,
            ),
            (
                format!("GET /callback?state=s&error=access_denied HTTP/1.1\nHost: {HOST}\n\n"),
                Callback::Denied,
            ),
        ] {
            let mut client = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            let (server, _) = listener.accept().await.unwrap();
            let (result, reply) = timeout(Duration::from_secs(2), async {
                tokio::join!(callback(server, HOST, "s"), async {
                    if head.len() > CALLBACK_HEAD_LIMIT {
                        // Keep the socket open: the missing final byte must not
                        // make the server wait for EOF or the read deadline.
                        client
                            .write_all(&head.as_bytes()[..CALLBACK_HEAD_LIMIT])
                            .await
                            .unwrap();
                    } else {
                        // Split the final blank line, including CR from LF.
                        let (first, last) = head.as_bytes().split_at(head.len().saturating_sub(1));
                        client.write_all(first).await.unwrap();
                        tokio::task::yield_now().await;
                        client.write_all(last).await.unwrap();
                        client.shutdown().await.unwrap();
                    }
                    let mut reply = String::new();
                    client.read_to_string(&mut reply).await.unwrap();
                    reply
                })
            })
            .await
            .unwrap();
            let status = if expected == Callback::Ignore {
                "HTTP/1.1 400 Bad Request"
            } else {
                "HTTP/1.1 200 OK"
            };
            assert_eq!(result.unwrap(), expected);
            assert!(reply.starts_with(status));
            assert!(reply.contains("\r\nCache-Control: no-store\r\n"));
            assert!(reply.contains("\r\nReferrer-Policy: no-referrer\r\n"));
            assert!(!reply.contains("synthetic-code"));
            assert!(!reply.contains("access_denied"));
        }
    }
}
