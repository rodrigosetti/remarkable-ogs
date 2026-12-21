use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::{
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

#[tokio::test]
async fn authenticates_before_delivery_and_never_replays_stale_generations() {
    let (socket, mut peer) = pair().await;
    let (commands, mut rx) = mpsc::channel(8);
    let (tx, mut events) = mpsc::channel(8);
    let client = serve(socket, "test", 23, 7, &mut rx, &tx);
    let server = async {
        let auth = read(&mut peer).await;
        assert_eq!(auth[0], "authenticate");
        assert_eq!(auth[1]["jwt"], "test");
        assert_eq!(auth[2], 1);
        let active = json!(["active_game", {"id": 9}]);
        push(&mut peer, active.clone()).await;
        push(&mut peer, json!([1,{"id": 23, "username": "Player"}])).await;
        let ping = read(&mut peer).await;
        assert_eq!(ping[0], "net/ping");
        assert!(
            matches!(events.recv().await, Some(Event::Connected { generation: 7, id: 23, username }) if username == "Player")
        );
        assert!(
            matches!(events.recv().await, Some(Event::Frame { generation: 7, frame }) if frame == active)
        );
        commands.send(Request::Game(Some(9))).await.unwrap();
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
        assert_eq!(read(&mut peer).await, current);
        push(&mut peer, json!(["user/jwt", "private"])).await;
        push(
            &mut peer,
            json!(["net/pong", {"client": 0, "server": 1000}]),
        )
        .await;
        push(
            &mut peer,
            json!(["net/pong", {"client": ping[1]["client"], "server": 50_000}]),
        )
        .await;
        let latency = read(&mut peer).await;
        assert_eq!(latency[0], "game/latency");
        assert_eq!(latency[1]["game_id"], 9);
        let expected = 50_000 + latency[1]["latency"].as_i64().unwrap() / 2;
        assert!(
            matches!(events.recv().await, Some(Event::Time { generation: 7, server_ms }) if server_ms == expected)
        );
        push(&mut peer, json!([2])).await;
        assert!(
            matches!(events.recv().await, Some(Event::Frame { generation: 7, frame }) if frame == json!([2]))
        );
        commands.send(Request::Reconnect).await.unwrap();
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
    let client = serve(socket, "test", 23, 1, &mut rx, &tx);
    let server = async {
        read(&mut peer).await;
        push(&mut peer, json!([1,{"id":23,"username":"Player"}])).await;
        assert_eq!(read(&mut peer).await[0], "net/ping");
        assert!(matches!(events.recv().await, Some(Event::Connected { .. })));
        commands.send(Request::Logout).await.unwrap();
        assert!(matches!(peer.next().await, Some(Ok(Message::Close(_)))));
    };
    let (exit, ()) = timeout(Duration::from_secs(3), async { tokio::join!(client, server) })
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
        let (result, ()) = tokio::join!(serve(socket, "private", 23, 7, &mut rx, &tx), async {
            read(&mut peer).await;
            push(&mut peer, json!(["active_game", {"id": 9}])).await;
            push(&mut peer, reply).await;
        });
        let error = result.unwrap_err();
        assert!(!format!("{error:?}").contains("private"));
        assert!(events.is_empty());
    }
}

#[test]
fn jittered_retry_window_saturates_without_overflow() {
    assert!(backoff(0, 0) < backoff(0, u8::MAX));
    assert!(backoff(0, u8::MAX) <= backoff(1, 0));
    assert_eq!(backoff(u32::MAX, u8::MAX), Duration::from_secs(16));
}
