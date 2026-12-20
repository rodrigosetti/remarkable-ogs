use std::{
    env,
    time::{Duration, SystemTime},
};

use reqwest::{Client, Response, StatusCode, redirect::Policy};
use serde::Deserialize;

use crate::{Failure, browser};

const TOKEN: &str = "https://online-go.com/oauth2/token/";
const CONFIG: &str = "https://online-go.com/api/v1/ui/config";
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
}

pub(super) struct Session {
    client_id: String,
    http: Client,
    tokens: MemoryTokens,
    player: Option<u64>,
}

fn checked(result: reqwest::Result<Response>) -> Result<Response, Failure> {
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

impl Session {
    pub async fn login() -> Result<Self, &'static str> {
        let client_id = env::var("OGS_CLIENT_ID")
            .ok()
            .filter(|id| !id.trim().is_empty())
            .ok_or(
                "Set OGS_CLIENT_ID to your public OGS application's client ID, then restart Goban.",
            )?;
        let http = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .user_agent(concat!("Goban/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| "Cannot initialize secure OGS sign-in.")?;
        let grant = browser::authorize(&client_id).await?;
        let reply = exchange(
            &http,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("redirect_uri", browser::REDIRECT_URI),
                ("code_verifier", &grant.verifier),
                ("code", &grant.code),
            ],
        )
        .await
        .map_err(|e| match e {
            Failure::Network => "Cannot reach OGS. Check your connection and sign in again.",
            _ => BAD_TOKEN,
        })?;
        let tokens = MemoryTokens::store(reply, None, SystemTime::now()).map_err(|_| BAD_TOKEN)?;
        Ok(Self {
            client_id,
            http,
            tokens,
            player: None,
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
        let reply = exchange(
            &self.http,
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &self.client_id),
                ("refresh_token", refresh),
            ],
        )
        .await
        .map_err(|e| match e {
            Failure::Network => e,
            _ => Failure::Login(EXPIRED),
        })?;
        self.tokens = MemoryTokens::store(reply, self.tokens.refresh.take(), SystemTime::now())?;
        Ok(())
    }

    // A JWT is only for the current socket. Always fetch a new one after loss,
    // and do not switch players in the middle of a session, even on renewal.
    pub async fn identity(&mut self) -> Result<(u64, String), Failure> {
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
        let id = user.id as u64;
        if *self.player.get_or_insert(id) != id {
            return Err(Failure::Login("OGS account changed. Please sign in again."));
        }
        Ok((id, jwt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
