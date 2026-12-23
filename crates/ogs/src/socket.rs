use std::time::Duration;

use futures_util::{
    FutureExt, SinkExt, StreamExt,
    future::{Fuse, FusedFuture},
};
use serde::Serialize;
use serde_json::Value;
use tokio::{
    net::TcpStream,
    sync::mpsc::{Receiver, Sender},
    time::{sleep_until, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::{
    Event, Failure, OverviewError, PlayerRank, Request,
    heartbeat::{Heartbeat, Stamp},
    overview,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const TIMEOUT: Duration = Duration::from_secs(12);
const AUTH_ID: u64 = 1;

// Use the two production routes the OGS web client selects on Apple devices.
const ROUTES: [&str; 2] = ["wss://wsp.online-go.com/", "wss://wss.online-go.com/"];

pub(super) async fn connect(attempt: u32) -> Result<Socket, Failure> {
    let config = WebSocketConfig::default()
        .max_frame_size(Some(4 * 1024 * 1024))
        .max_message_size(Some(4 * 1024 * 1024));
    let url = ROUTES[attempt as usize % ROUTES.len()];
    let (socket, _) = timeout(TIMEOUT, connect_async_with_config(url, Some(config), true))
        .await
        .map_err(|_| Failure::Network)?
        .map_err(|_| Failure::Network)?;
    Ok(socket)
}

async fn send(socket: &mut Socket, frame: impl Serialize) -> Result<(), Failure> {
    let text = serde_json::to_string(&frame).map_err(|_| Failure::Network)?;
    timeout(Duration::from_secs(5), socket.send(Message::text(text)))
        .await
        .map_err(|_| Failure::Network)?
        .map_err(|_| Failure::Network)
}

async fn next(socket: &mut Socket) -> Result<Option<Value>, Failure> {
    loop {
        let text = match socket.next().await {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(_))) => {
                // Tungstenite queues the peer's close reply until the next I/O.
                let _ = timeout(Duration::from_secs(1), socket.flush()).await;
                return Ok(None);
            }
            None => return Ok(None),
            // Tungstenite answers protocol-level pings on its next read/write.
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => return Err(Failure::Network),
        };
        let frame: Value = serde_json::from_str(&text).map_err(|_| Failure::Network)?;
        if !frame.is_array() {
            return Err(Failure::Network);
        }
        match frame[0].as_str() {
            // Never expose JWT updates to the rest of the app. On reconnect
            // we request a fresh JWT rather than caching this push.
            Some("user/jwt") => {}
            Some("HUP") => return Err(Failure::Network),
            _ => return Ok(Some(frame)),
        }
    }
}

#[derive(Serialize)]
struct Authenticate<'a> {
    jwt: &'a str,
    client: &'static str,
    client_version: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SocketExit {
    Reconnect,
    Logout,
}

pub(super) struct Connection {
    socket: Socket,
    id: u64,
    pub(super) username: String,
    rank: PlayerRank,
    early: Vec<Value>,
}

impl Connection {
    pub async fn open(
        mut socket: Socket,
        jwt: &str,
        expected_id: u64,
        rank: PlayerRank,
    ) -> Result<Self, Failure> {
        let auth = Authenticate {
            jwt,
            client: "Goban",
            client_version: env!("CARGO_PKG_VERSION"),
        };
        send(&mut socket, ("authenticate", auth, AUTH_ID)).await?;
        timeout(TIMEOUT, async {
            // Account events (notably active_game) may precede the reply.
            // Never publish them until we have validated the player's ID.
            let mut early = Vec::new();
            loop {
                let mut frame = next(&mut socket).await?.ok_or(Failure::Network)?;
                if frame[0] == "ERROR" {
                    return Err(Failure::Unauthorized);
                }
                if frame[0].as_u64() != Some(AUTH_ID) {
                    if early.len() >= 128 {
                        return Err(Failure::Network);
                    }
                    early.push(frame);
                    continue;
                }
                if !frame[2].is_null() {
                    return Err(Failure::Unauthorized);
                }
                let id = frame[1]["id"]
                    .as_u64()
                    .filter(|id| *id != 0)
                    .ok_or(Failure::Unauthorized)?;
                if id != expected_id {
                    return Err(Failure::Login(
                        "OGS authenticated a different account. Please sign in again.",
                    ));
                }
                let Value::String(username) = frame[1]["username"].take() else {
                    return Err(Failure::Unauthorized);
                };
                return Ok(Self {
                    socket,
                    id,
                    username,
                    rank: rank.or(PlayerRank::from_player(&frame[1])),
                    early,
                });
            }
        })
        .await
        .map_err(|_| Failure::Network)?
    }

    pub async fn pump(
        self,
        generation: u64,
        rx: &mut Receiver<Request>,
        tx: &Sender<Event>,
        overview_request: impl Fn() -> Result<reqwest::RequestBuilder, OverviewError>,
    ) -> Result<SocketExit, Failure> {
        let Self {
            mut socket,
            id,
            username,
            rank,
            early,
        } = self;
        // A new socket has no subscribed board until its own gamedata arrives.
        let mut game = None;
        let mut heartbeat = Heartbeat::new();
        send(&mut socket, ("net/ping", heartbeat.ping(Stamp::now()))).await?;
        tx.send(Event::Connected {
            generation,
            id,
            username,
            rank,
        })
        .await
        .map_err(|_| Failure::Network)?;
        for frame in early {
            tx.send(Event::Frame { generation, frame })
                .await
                .map_err(|_| Failure::Network)?;
        }
        // One in-flight GET, owned by this authenticated generation. Dropping
        // the pump cancels HTTP and leaves no sender behind on a parse task.
        let mut pending = Fuse::terminated();
        loop {
            tokio::select! {
                () = tx.closed() => return Ok(SocketExit::Logout),
                event = &mut pending, if !pending.is_terminated() => {
                    tx.send(event).await.map_err(|_| Failure::Network)?;
                }
                () = sleep_until(heartbeat.deadline(game.is_some())) => {
                    let now = Stamp::now();
                    heartbeat.check(now)?;
                    send(&mut socket, ("net/ping", heartbeat.ping(now))).await?;
                }
                request = rx.recv() => {
                    match request {
                        Some(Request::Reconnect(target)) if target != generation => {}
                        None | Some(Request::Logout | Request::Reconnect(_)) => {
                            let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
                            return Ok(if matches!(request, Some(Request::Reconnect(_))) {
                                SocketExit::Reconnect
                            } else {
                                SocketExit::Logout
                            });
                        }
                        Some(Request::Game { generation: target, id }) if target == generation => game = id,
                        Some(Request::Overview { generation: target, request_id }) if target == generation => {
                            let request = if pending.is_terminated() {
                                overview_request()
                            } else {
                                Err(OverviewError::Busy)
                            };
                            match request {
                                Ok(request) => {
                                    pending = async move {
                                        let result = overview::fetch(request).await;
                                        Event::Overview { generation, request_id, result }
                                    }.boxed().fuse();
                                }
                                Err(error) => {
                                    tx.send(Event::Overview { generation, request_id, result: Err(error) })
                                        .await.map_err(|_| Failure::Network)?;
                                }
                            }
                        }
                        Some(Request::Send { generation: target, frame }) if target == generation => {
                            heartbeat.check(Stamp::now())?;
                            send(&mut socket, frame).await?;
                        }
                        // Never queue a frame for retransmission on another socket.
                        Some(Request::Game { .. } | Request::Send { .. } | Request::Overview { .. } | Request::Login | Request::CancelLogin | Request::Forget) => {}
                    }
                }
                incoming = next(&mut socket) => {
                    let Some(frame) = incoming? else { return Ok(SocketExit::Reconnect) };
                    let now = Stamp::now();
                    heartbeat.check(now)?;
                    if frame[0] == "net/pong" {
                        let Some(server_ms) = heartbeat.pong(&frame[1], now) else { continue };
                        tx.send(Event::Time { generation, server_ms }).await.map_err(|_| Failure::Network)?;
                        if let Some(game_id) = game {
                            let report = serde_json::json!({ "game_id": game_id, "latency": heartbeat.latency });
                            send(&mut socket, ("game/latency", report)).await?;
                        }
                    } else if frame[0].as_u64() != Some(AUTH_ID) {
                        tx.send(Event::Frame { generation, frame }).await.map_err(|_| Failure::Network)?;
                    }
                }
            }
        }
    }
}

/// Drive one test socket. Overview fixtures use a separate loopback port,
/// never the OAuth client, environment proxies, redirects or a supplied URL.
///
/// # Errors
///
/// Returns an error if authentication fails, the socket or heartbeat fails,
/// or an event cannot be delivered to the receiver.
pub async fn serve(
    socket: Socket,
    jwt: &str,
    expected_id: u64,
    generation: u64,
    overview_port: Option<u16>,
    rx: &mut Receiver<Request>,
    tx: &Sender<Event>,
) -> anyhow::Result<SocketExit> {
    let connection = Connection::open(socket, jwt, expected_id, PlayerRank::default()).await?;
    let fixture = overview_port.and_then(|port| {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()
            .ok()?;
        Some((
            client,
            format!("http://127.0.0.1:{port}/api/v1/ui/overview"),
        ))
    });
    let request = || {
        let (client, url) = fixture.as_ref().ok_or(OverviewError::Unavailable)?;
        Ok(client.get(url).header("X-Goban-Test-Player", expected_id))
    };
    Ok(connection.pump(generation, rx, tx, request).await?)
}
