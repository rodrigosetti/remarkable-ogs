mod browser;
mod heartbeat;
mod overview;
mod rank;
mod session;
mod socket;
mod store;

use std::time::Duration;

use serde_json::Value;
use session::Session;
use socket::Connection;
use tokio::{
    sync::mpsc::{Receiver, Sender},
    time::{Instant, sleep, timeout},
};

pub use overview::{ActiveGame, Overview, OverviewError, Player};
pub use rank::PlayerRank;
pub use socket::{SocketExit, serve};

#[derive(Debug)]
pub enum Request {
    Login,
    Logout,
    CancelLogin,
    Forget,
    Send { generation: u64, frame: Value },
    Overview { generation: u64, request_id: u64 },
    Game { generation: u64, id: Option<u64> },
    Reconnect(u64),
}

#[derive(Debug)]
pub enum Event {
    Pairing {
        callback: String,
        modules: String,
    },
    Authorizing,
    Connected {
        generation: u64,
        id: u64,
        username: String,
        rank: PlayerRank,
    },
    Frame {
        generation: u64,
        frame: Value,
    },
    Overview {
        generation: u64,
        request_id: u64,
        result: Result<Overview, OverviewError>,
    },
    /// Estimated server epoch in milliseconds at receipt of a matched pong.
    Time {
        generation: u64,
        server_ms: i64,
    },
    Disconnected,
    LoginRequired(String),
}

#[derive(Default)]
pub struct LoginOptions {
    pub phone: bool,
    pub saved: bool,
    pub username: Option<String>,
}

/// Tablet sign-in is always explicit, including renewal on a new launch.
pub fn login_options() -> LoginOptions {
    let phone = store::tablet();
    let account = phone
        .then(store::Store::local)
        .and_then(Result::ok)
        .filter(store::Store::exists);
    LoginOptions {
        phone,
        saved: account.is_some(),
        username: account.and_then(|store| store.username()),
    }
}

// Only static, locally authored messages cross the login/UI boundary. No
// OAuth responses, socket errors, request URLs or authorization codes.
#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("The connection to OGS was interrupted.")]
    Network,
    #[error("OGS could not authenticate this session.")]
    Unauthorized,
    #[error("{0}")]
    Login(&'static str),
}

fn backoff(failures: u32, jitter: u8) -> Duration {
    let base = 250u64 << failures.min(5);
    Duration::from_millis(base + base * u64::from(jitter) / 255)
}

async fn play(
    mut session: Session,
    generation: &mut u64,
    rx: &mut Receiver<Request>,
    tx: &Sender<Event>,
) -> Result<(), &'static str> {
    let mut failures = 0;
    let mut disconnected = false;
    let mut need_refresh = false;
    let mut refreshed = false;
    while !rx.is_closed() {
        let result = async {
            if need_refresh || session.until_renewal().is_zero() {
                session.refresh().await?;
                need_refresh = false;
                refreshed = true;
            }
            let (id, jwt, rank) = session.identity().await?;
            let socket = socket::connect(failures).await?;
            let connection = Connection::open(socket, &jwt, id, rank).await?;
            drop(jwt);
            if let Some(store) = &session.store {
                store.remember_username(&connection.username);
            }
            refreshed = false;
            disconnected = false;
            *generation += 1;
            let started = Instant::now();
            let result = timeout(
                session.until_renewal(),
                connection.pump(*generation, rx, tx, || session.overview()),
            )
            .await;
            // A server repeatedly accepting then dropping sockets must still
            // back off. Reset after at least one complete idle ping cycle.
            if started.elapsed() >= Duration::from_secs(15) {
                failures = 0;
            }
            result.unwrap_or(Err(Failure::Network))
        }
        .await;
        if rx.is_closed() {
            return Ok(());
        }
        match result {
            Err(Failure::Login(message)) => return Err(message),
            Err(Failure::Unauthorized) if refreshed => {
                return Err("OGS did not authenticate this account. Please sign in again.");
            }
            Err(Failure::Unauthorized) => need_refresh = true,
            Ok(SocketExit::Logout) => return Ok(()),
            Err(Failure::Network) | Ok(SocketExit::Reconnect) => {}
        }
        if !disconnected {
            if tx.send(Event::Disconnected).await.is_err() {
                return Ok(());
            }
            disconnected = true;
        }
        let delay = sleep(backoff(failures, rand::random()));
        tokio::pin!(delay);
        failures = failures.saturating_add(1);
        loop {
            tokio::select! {
                () = &mut delay => break,
                request = rx.recv() => match request {
                    None | Some(Request::Logout) => return Ok(()),
                    Some(Request::Reconnect(target)) if target == *generation => break,
                    Some(Request::Game { .. } | Request::Reconnect(_) | Request::Send { .. } | Request::Overview { .. } | Request::Login | Request::CancelLogin | Request::Forget) => {}
                }
            }
        }
    }
    Ok(())
}

/// Remain offline until Login. The event receiver's lifetime also owns any
/// in-flight browser callback, token exchange, timers and socket operations.
pub async fn run(mut rx: Receiver<Request>, tx: Sender<Event>) {
    let worker = async {
        let mut generation = 0;
        while let Some(request) = rx.recv().await {
            if matches!(request, Request::Forget) && store::tablet() {
                let message = match store::Store::local()
                    .and_then(|s| s.forget().map_err(|_| store::STORAGE_ERROR))
                {
                    Ok(()) => "Saved account removed from this device.",
                    Err(message) => message,
                };
                if tx.send(Event::LoginRequired(message.into())).await.is_err() {
                    return;
                }
                continue;
            }
            if !matches!(request, Request::Login) {
                continue;
            }
            let message = match Session::login(&tx, &mut rx).await {
                Ok(session) => match play(session, &mut generation, &mut rx, &tx).await {
                    Ok(()) if rx.is_closed() => return,
                    Ok(()) => "",
                    Err(message) => message,
                },
                Err(message) => message,
            };
            if tx.send(Event::LoginRequired(message.into())).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = worker => {}
        () = tx.closed() => {}
    }
}

#[cfg(test)]
mod tests;
