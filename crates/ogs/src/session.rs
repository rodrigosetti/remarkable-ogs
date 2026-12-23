use std::{
    env,
    time::{Duration, SystemTime},
};

use reqwest::{Client, Response, StatusCode, redirect::Policy};
use serde::Deserialize;

use crate::{
    Event, Failure, OverviewError, PlayerRank, Request, browser,
    store::{self, STORAGE_ERROR, Store},
};
use tokio::sync::mpsc::{Receiver, Sender};

const TOKEN: &str = "https://online-go.com/oauth2/token/";
const CONFIG: &str = "https://online-go.com/api/v1/ui/config";
const OVERVIEW: &str = "https://online-go.com/api/v1/ui/overview";
const BAD_TOKEN: &str =
    "OGS did not return valid credentials. Check the public client registration.";
const EXPIRED: &str = "OGS authorization expired. Please sign in again.";

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    token_type: String,
    expires_in: u64,
}

struct MemoryTokens {
    access: String,
    refresh: Option<String>,
    renew_at: SystemTime,
}

impl MemoryTokens {
    fn store(
        reply: TokenReply,
        previous: Option<String>,
        now: SystemTime,
    ) -> Result<Self, Failure> {
        if !reply.token_type.eq_ignore_ascii_case("bearer")
            || reply.access_token.is_empty()
            || reply.expires_in == 0
        {
            return Err(Failure::Login(BAD_TOKEN));
        }
        let lead = (reply.expires_in / 10).min(60);
        let renew_at = now
            .checked_add(Duration::from_secs(reply.expires_in - lead))
            .ok_or(Failure::Login(BAD_TOKEN))?;
        Ok(Self {
            access: reply.access_token,
            refresh: reply.refresh_token.or(previous),
            renew_at,
        })
    }
}

#[derive(Deserialize)]
struct Config {
    user: Option<User>,
    user_jwt: Option<String>,
}

#[derive(Deserialize)]
struct User {
    id: i64,
    #[serde(default)]
    anonymous: bool,
    #[serde(flatten)]
    rank: PlayerRank,
}

pub(super) struct Session {
    client_id: String,
    http: Client,
    tokens: MemoryTokens,
    player: Option<u64>,
    pub(super) store: Option<Store>,
}

pub(super) fn checked(result: reqwest::Result<Response>) -> Result<Response, Failure> {
    let response = result.map_err(|_| Failure::Network)?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Unauthorized),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT => Err(Failure::Network),
        s if s.is_server_error() => Err(Failure::Network),
        s if s.is_success() => Ok(response),
        _ => Err(Failure::Login(
            "OGS rejected the request. Check the app registration and sign in again.",
        )),
    }
}

async fn exchange(http: &Client, form: &[(&str, &str)]) -> Result<TokenReply, Failure> {
    let response = checked(http.post(TOKEN).form(form).send().await)?;
    response.json().await.map_err(|_| Failure::Login(BAD_TOKEN))
}

async fn renew(
    http: &Client,
    client_id: &str,
    refresh: &str,
    store: Option<&Store>,
) -> Result<TokenReply, Failure> {
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh),
    ];
    match exchange(http, &form).await {
        Err(Failure::Network) => Err(Failure::Network),
        Err(_) => {
            if let Some(store) = store {
                store.forget().map_err(|_| Failure::Login(STORAGE_ERROR))?;
            }
            Err(Failure::Login(EXPIRED))
        }
        Ok(reply) => Ok(reply),
    }
}

fn credentials(
    reply: TokenReply,
    previous: Option<String>,
    store: Option<&Store>,
) -> Result<MemoryTokens, &'static str> {
    let rotated = reply.refresh_token.is_some();
    let tokens = MemoryTokens::store(reply, previous, SystemTime::now()).map_err(|_| BAD_TOKEN)?;
    if let Some(store) = store {
        let refresh = tokens
            .refresh
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or(BAD_TOKEN)?;
        if rotated {
            store.save(refresh).map_err(|_| STORAGE_ERROR)?;
        }
    }
    Ok(tokens)
}

impl Session {
    pub async fn login(
        tx: &Sender<Event>,
        rx: &mut Receiver<Request>,
    ) -> Result<Self, &'static str> {
        let store = store::tablet().then(Store::local).transpose()?;
        let client_id = env::var("OGS_CLIENT_ID")
            .ok()
            .or_else(|| option_env!("GOBAN_TABLET_CLIENT_ID").map(str::to_owned))
            .filter(|id| !id.trim().is_empty())
            .ok_or("Configure the public OGS client ID before packaging or launching Goban.")?;
        let http = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .user_agent(concat!("Goban/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| "Cannot initialize secure OGS sign-in.")?;
        let saved = match &store {
            Some(s) => s.load().map_err(|_| STORAGE_ERROR)?,
            None => None,
        };
        let reply = if let Some(refresh) = saved.as_deref() {
            renew(&http, &client_id, refresh, store.as_ref())
                .await
                .map_err(|e| match e {
                    Failure::Network => "Cannot reach OGS. Check Wi-Fi and try again.",
                    Failure::Login(message) => message,
                    Failure::Unauthorized => EXPIRED,
                })?
        } else {
            let grant = browser::authorize(&client_id, store.is_some(), tx, rx).await?;
            exchange(
                &http,
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", &client_id),
                    ("redirect_uri", &grant.redirect),
                    ("code_verifier", &grant.verifier),
                    ("code", &grant.code),
                ],
            )
            .await
            .map_err(|e| match e {
                Failure::Network => "Cannot reach OGS. Check your connection and sign in again.",
                _ => BAD_TOKEN,
            })?
        };
        let tokens = credentials(reply, saved, store.as_ref())?;
        Ok(Self {
            client_id,
            http,
            tokens,
            player: None,
            store,
        })
    }

    pub fn until_renewal(&self) -> Duration {
        self.tokens
            .renew_at
            .duration_since(SystemTime::now())
            .unwrap_or_default()
    }

    pub async fn refresh(&mut self) -> Result<(), Failure> {
        let refresh = self
            .tokens
            .refresh
            .as_deref()
            .ok_or(Failure::Login(EXPIRED))?;
        let reply = renew(&self.http, &self.client_id, refresh, self.store.as_ref()).await?;
        self.tokens = credentials(reply, self.tokens.refresh.take(), self.store.as_ref())
            .map_err(Failure::Login)?;
        Ok(())
    }

    // The pump is scoped to until_renewal(). Only play() renews credentials;
    // an overview denial must not tear down a working game socket.
    pub fn overview(&self) -> Result<reqwest::RequestBuilder, OverviewError> {
        if self.until_renewal().is_zero() {
            return Err(OverviewError::Unauthorized);
        }
        Ok(self.http.get(OVERVIEW).bearer_auth(&self.tokens.access))
    }

    // A JWT is only for the current socket. Always fetch a new one after loss,
    // and do not switch players in the middle of a session, even on renewal.
    pub async fn identity(&mut self) -> Result<(u64, String, PlayerRank), Failure> {
        let response = checked(
            self.http
                .get(CONFIG)
                .bearer_auth(&self.tokens.access)
                .send()
                .await,
        )?;
        let config: Config = response
            .json()
            .await
            .map_err(|_| Failure::Login("OGS did not return an account configuration."))?;
        let user = config
            .user
            .filter(|u| !u.anonymous && u.id > 0)
            .ok_or(Failure::Unauthorized)?;
        let jwt = config
            .user_jwt
            .filter(|v| !v.is_empty())
            .ok_or(Failure::Unauthorized)?;
        let id = user.id.cast_unsigned();
        if *self.player.get_or_insert(id) != id {
            return Err(Failure::Login("OGS account changed. Please sign in again."));
        }
        Ok((id, jwt, user.rank))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_exposes_only_available_account_ranks() {
        for (user, expected) in [
            (serde_json::json!({"id":7,"ranking":13}), Some("17k")),
            (serde_json::json!({"id":7,"ranking":-0.1}), None),
            (serde_json::json!({"id":7,"ranking":29.9}), Some("1k")),
            (serde_json::json!({"id":7,"ranking":56.9}), Some("27d")),
            (serde_json::json!({"id":7,"ranking":57}), None),
            (serde_json::json!({"id":7,"ranking":1037.5}), None),
            (
                serde_json::json!({"id":7,"ranking":13,"ratings":{"overall":{"rating":2000,"deviation":70}}}),
                Some("1d"),
            ),
            (
                serde_json::json!({"id":7,"ranking":13,"ratings":{"overall":{"rating":2000,"deviation":160}}}),
                None,
            ),
            (serde_json::json!({"id":7,"ranking":-1000}), None),
            (serde_json::json!({"id":7,"ranking":"unknown"}), None),
            (
                serde_json::json!({"id":7,"ranking":1037,"professional":true}),
                Some("1p"),
            ),
            (serde_json::json!({"id":7}), None),
        ] {
            let config: Config = serde_json::from_value(serde_json::json!({"user":user})).unwrap();
            assert_eq!(config.user.unwrap().rank.label().as_deref(), expected);
        }
    }

    #[test]
    fn overview_uses_current_bearer_only_until_renewal() {
        let mut session = Session {
            client_id: "test".into(),
            http: Client::builder().https_only(true).build().unwrap(),
            tokens: MemoryTokens {
                access: "synthetic-access".into(),
                refresh: Some("synthetic-refresh".into()),
                renew_at: SystemTime::now() + Duration::from_secs(60),
            },
            player: Some(23),
            store: None,
        };
        let request = session.overview().unwrap().build().unwrap();
        assert_eq!(request.method(), reqwest::Method::GET);
        assert_eq!(
            request.url().as_str(),
            "https://online-go.com/api/v1/ui/overview"
        );
        assert!(request.headers()["authorization"] == "Bearer synthetic-access");
        session.tokens.renew_at = SystemTime::UNIX_EPOCH;
        assert!(matches!(
            session.overview(),
            Err(OverviewError::Unauthorized)
        ));
    }

    #[test]
    fn renewal_rotates_refresh_token_and_honors_short_lifetimes() {
        let reply = |token: Option<&str>| TokenReply {
            access_token: "new".into(),
            refresh_token: token.map(str::to_owned),
            token_type: "Bearer".into(),
            expires_in: 30,
        };
        let now = SystemTime::UNIX_EPOCH;
        let tokens = MemoryTokens::store(reply(Some("rotated")), Some("old".into()), now).unwrap();
        assert_eq!(tokens.refresh.as_deref(), Some("rotated"));
        assert_eq!(tokens.renew_at, now + Duration::from_secs(27));
        let renewed = MemoryTokens::store(reply(None), tokens.refresh, now).unwrap();
        assert_eq!(renewed.refresh.as_deref(), Some("rotated"));
    }
}
