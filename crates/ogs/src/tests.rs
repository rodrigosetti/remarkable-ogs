use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, accept_async, connect_async, tungstenite::Message,
};

use super::*;

type Peer = WebSocketStream<TcpStream>;

async fn pair() -> (WebSocketStream<MaybeTlsStream<TcpStream>>, Peer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let (client, peer) = tokio::join!(connect_async(url), async {
        let (stream, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        accept_async(stream).await.unwrap()
    });
    (client.unwrap().0, peer)
}

async fn read(peer: &mut Peer) -> Value {
    let message = peer.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn push(peer: &mut Peer, frame: Value) {
    peer.send(Message::text(frame.to_string())).await.unwrap();
}

async fn overview_get(listener: &TcpListener, id: u64) -> TcpStream {
    let (socket, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(socket);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
    }
    let headers = headers.to_ascii_lowercase();
    assert!(headers.starts_with("get /api/v1/ui/overview http/1.1\r\n"));
    assert!(headers.contains(&format!("\r\nx-goban-test-player: {id}\r\n")));
    assert!(!headers.contains("authorization"));
    reader.into_inner()
}

async fn reply(mut socket: TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.unwrap();
}

async fn check_game_traffic(
    peer: &mut Peer,
    commands: &mpsc::Sender<Request>,
    events: &mut mpsc::Receiver<Event>,
    ping: &Value,
) {
    for (generation, id) in [(7, Some(9)), (6, Some(22)), (6, None)] {
        commands
            .send(Request::Game { generation, id })
            .await
            .unwrap();
    }
    commands.send(Request::Reconnect(6)).await.unwrap();
    commands
        .send(Request::Send {
            generation: 6,
            frame: json!(["old", {}, 2]),
        })
        .await
        .unwrap();
    let current = json!(["game/connect", {"game_id": 9, "chat": false}, 2]);
    commands
        .send(Request::Send {
            generation: 7,
            frame: current.clone(),
        })
        .await
        .unwrap();
    assert_eq!(read(peer).await, current);
    push(peer, json!(["user/jwt", "private"])).await;
    push(peer, json!(["net/pong", {"client": 0, "server": 1000}])).await;
    push(
        peer,
        json!(["net/pong", {"client": ping[1]["client"], "server": 50_000}]),
    )
    .await;
    let latency = read(peer).await;
    assert_eq!(latency[0], "game/latency");
    assert_eq!(latency[1]["game_id"], 9);
    let expected = 50_000 + latency[1]["latency"].as_i64().unwrap() / 2;
    assert!(
        matches!(events.recv().await, Some(Event::Time { generation: 7, server_ms }) if server_ms == expected)
    );
    push(peer, json!([2])).await;
    assert!(
        matches!(events.recv().await, Some(Event::Frame { generation: 7, frame }) if frame == json!([2]))
    );
}

#[tokio::test]
async fn authenticates_before_delivery_and_never_replays_stale_generations() {
    let (socket, mut peer) = pair().await;
    let (commands, mut rx) = mpsc::channel(8);
    let (tx, mut events) = mpsc::channel(8);
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    let client = serve(socket, "test", 23, 7, Some(port), &mut rx, &tx);
    let server = async {
        let auth = read(&mut peer).await;
        assert_eq!(auth[0], "authenticate");
        assert_eq!(auth[1]["jwt"], "test");
        assert_eq!(auth[2], 1);
        let active = json!(["active_game", {"id": 9}]);
        push(&mut peer, active.clone()).await;
        push(
            &mut peer,
            json!([1,{"id": 23, "username": "Player", "ranking": 13}]),
        )
        .await;
        let ping = read(&mut peer).await;
        assert_eq!(ping[0], "net/ping");
        assert!(
            matches!(events.recv().await, Some(Event::Connected { generation: 7, id: 23, username, rank })
                if username == "Player" && rank.label().as_deref() == Some("17k"))
        );
        assert!(
            matches!(events.recv().await, Some(Event::Frame { generation: 7, frame }) if frame == active)
        );
        for (generation, request_id) in [(6, 10), (7, 11)] {
            commands
                .send(Request::Overview {
                    generation,
                    request_id,
                })
                .await
                .unwrap();
        }
        // Hold the HTTP reply until game commands, pongs and broadcasts pass.
        let delayed = overview_get(&http, 23).await;
        commands
            .send(Request::Overview {
                generation: 7,
                request_id: 12,
            })
            .await
            .unwrap();
        assert!(matches!(
            events.recv().await,
            Some(Event::Overview {
                generation: 7,
                request_id: 12,
                result: Err(OverviewError::Busy)
            })
        ));
        check_game_traffic(&mut peer, &commands, &mut events, &ping).await;
        reply(
            delayed,
            "200 OK",
            r#"{"active_games":[{"id":42,"width":13,"height":13,
            "black":{"id":23,"username":"Player"},"white":{"id":9,"username":"Other"},
            "json":{"phase":"play","private":true,"moves":[[1,2]]}}]}"#,
        )
        .await;
        let Some(Event::Overview {
            generation: 7,
            request_id: 11,
            result: Ok(list),
        }) = events.recv().await
        else {
            panic!("missing current overview");
        };
        assert_eq!(list.games[0].id, 42);
        assert_eq!(list.games[0].move_number, Some(1));
        // No implicit board subscriptions or replay.
        commands
            .send(Request::Send {
                generation: 7,
                frame: json!(["automatch/list", {}]),
            })
            .await
            .unwrap();
        assert_eq!(read(&mut peer).await, json!(["automatch/list", {}]));
        commands.send(Request::Reconnect(7)).await.unwrap();
    };
    timeout(Duration::from_secs(3), async {
        let (result, ()) = tokio::join!(client, server);
        assert_eq!(result.unwrap(), SocketExit::Reconnect);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn logout_closes_socket_without_requesting_reconnect() {
    let (socket, mut peer) = pair().await;
    let (commands, mut rx) = mpsc::channel(1);
    let (tx, mut events) = mpsc::channel(1);
    let client = serve(socket, "test", 23, 1, None, &mut rx, &tx);
    let server = async {
        read(&mut peer).await;
        push(&mut peer, json!([1,{"id":23,"username":"Player"}])).await;
        assert_eq!(read(&mut peer).await[0], "net/ping");
        assert!(matches!(events.recv().await, Some(Event::Connected { .. })));
        commands.send(Request::Logout).await.unwrap();
        assert!(matches!(peer.next().await, Some(Ok(Message::Close(_)))));
    };
    let (exit, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(client, server)
    })
    .await
    .unwrap();
    assert_eq!(exit.unwrap(), SocketExit::Logout);
}

#[tokio::test]
async fn rejected_and_wrong_account_replies_publish_nothing() {
    for reply in [
        json!([1, null, {"message": "private"}]),
        json!([1,{"id": 4,"username": "private"}]),
    ] {
        let (socket, mut peer) = pair().await;
        let (_commands, mut rx) = mpsc::channel(1);
        let (tx, events) = mpsc::channel(4);
        let (result, ()) =
            tokio::join!(serve(socket, "private", 23, 7, None, &mut rx, &tx), async {
                read(&mut peer).await;
                push(&mut peer, json!(["active_game", {"id": 9}])).await;
                push(&mut peer, reply).await;
            });
        let error = result.unwrap_err();
        assert!(!format!("{error:?}").contains("private"));
        assert!(events.is_empty());
    }
}

#[tokio::test]
async fn list_failures_are_private_and_do_not_disconnect_play() {
    let (socket, mut peer) = pair().await;
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    let (commands, mut rx) = mpsc::channel(4);
    let (tx, mut events) = mpsc::channel(4);
    let client = serve(socket, "fixture", 7, 1, Some(port), &mut rx, &tx);
    let server = async {
        read(&mut peer).await;
        push(&mut peer, json!([1,{"id":7,"username":"Player"}])).await;
        assert_eq!(read(&mut peer).await[0], "net/ping");
        assert!(matches!(events.recv().await, Some(Event::Connected { .. })));
        for (request_id, status, expected) in [
            (1, "401 Unauthorized", OverviewError::Unauthorized),
            (2, "403 Forbidden", OverviewError::Unauthorized),
            (3, "503 Service Unavailable", OverviewError::Unavailable),
            (4, "200 OK", OverviewError::Invalid),
            (
                5,
                "302 Found\r\nLocation: /redirect",
                OverviewError::Unavailable,
            ),
            (6, "oversize", OverviewError::TooLarge),
        ] {
            commands
                .send(Request::Overview {
                    generation: 1,
                    request_id,
                })
                .await
                .unwrap();
            let mut stream = overview_get(&http, 7).await;
            if status == "oversize" {
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4294967296\r\n\r\n")
                    .await
                    .unwrap();
            } else {
                reply(stream, status, r#"{"error":"server-secret"}"#).await;
            }
            let event = events.recv().await.unwrap();
            assert!(!format!("{event:?}").contains("server-secret"));
            assert!(
                matches!(event, Event::Overview {generation: 1, request_id: id, result: Err(e)}
                if id == request_id && e == expected)
            );
        }
        commands
            .send(Request::Overview {
                generation: 1,
                request_id: 7,
            })
            .await
            .unwrap();
        reply(
            overview_get(&http, 7).await,
            "200 OK",
            r#"{"active_games":[]}"#,
        )
        .await;
        assert!(
            matches!(events.recv().await, Some(Event::Overview {generation: 1, request_id: 7,
            result: Ok(list)}) if list.games.is_empty())
        );
        push(&mut peer, json!(["game/9/move", {"move_number":20}])).await;
        assert!(
            matches!(events.recv().await, Some(Event::Frame {frame, ..}) if frame[0] == "game/9/move")
        );
        commands.send(Request::Logout).await.unwrap();
    };
    let (exit, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(client, server)
    })
    .await
    .unwrap();
    assert_eq!(exit.unwrap(), SocketExit::Logout);
}

#[tokio::test]
async fn reconnect_and_logout_drop_http_before_the_next_account() {
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    let (commands, mut rx) = mpsc::channel(4);
    let (tx, mut events) = mpsc::channel(4);
    timeout(Duration::from_secs(3), async {
        for (generation, id, exit) in [(1,7,SocketExit::Reconnect), (2,7,SocketExit::Logout), (3,9,SocketExit::Logout)] {
            let (socket, mut peer) = pair().await;
            let client = serve(socket, "fixture", id, generation, Some(port), &mut rx, &tx);
            let server = async {
                read(&mut peer).await;
                push(&mut peer, json!([1,{"id":id,"username":"Player"}])).await;
                read(&mut peer).await;
                assert!(matches!(events.recv().await, Some(Event::Connected {id: account, ..}) if account == id));
                commands.send(Request::Overview {generation, request_id: 1}).await.unwrap();
                let stream = overview_get(&http, id).await;
                commands.send(if exit == SocketExit::Reconnect { Request::Reconnect(generation) } else { Request::Logout }).await.unwrap();
                assert!(matches!(peer.next().await, Some(Ok(Message::Close(_)))));
                stream
            };
            let (result, mut stream) = tokio::join!(client, server);
            assert_eq!(result.unwrap(), exit);
            assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
            assert!(events.is_empty());
        }
    }).await.unwrap();
}

#[test]
fn jittered_retry_window_saturates_without_overflow() {
    assert!(backoff(0, 0) < backoff(0, u8::MAX));
    assert!(backoff(0, u8::MAX) <= backoff(1, 0));
    assert_eq!(backoff(u32::MAX, u8::MAX), Duration::from_secs(16));
}
