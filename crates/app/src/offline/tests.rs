use super::*;
use crate::session::Session;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

#[test]
fn remote_setup_rejects_public_or_invalid_destinations_and_cannot_sign_in() {
    let mut session = Session::new(false);
    session.intent(Intent::Remote, 0);
    session.intent(Intent::Login, 0);
    for (host, port, rank) in [
        ("0.0.0.0", 19190, 0),
        ("203.0.113.1", 19190, 0),
        ("192.168.0.256", 19190, 0),
        ("192.168.0.1", 0, 0),
        ("192.168.0.1", 65536, 0),
        ("192.168.0.1", 19190, -21),
        ("192.168.0.1", 19190, 10),
    ] {
        session.intent(
            Intent::StartRemote {
                host: host.into(),
                port,
                color: 1,
                rank,
            },
            0,
        );
        let status = session.ui.last().unwrap();
        assert_eq!(status["screen"], "remote");
        assert_eq!(status["busy"], false);
        assert_ne!(status["note"], "");
    }
    session.intent(Intent::Lobby, 0);
    assert_eq!(session.ui.last().unwrap()["screen"], "signin");
    assert!(session.requests.is_empty());
}

// Close the stream without a reply at a precise point in a GTP exchange.
async fn connection(listener: &TcpListener, turns: &[(&str, &str)]) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut peer = BufReader::new(socket);
    let setup = [
        ("name", "KataGo"),
        (
            "list_commands",
            "play\ngenmove\nundo\nfinal_status_list\nkata-get-param\nkata-set-param",
        ),
        ("kata-get-param humanSLProfile", "rank_5k"),
        ("kata-set-param humanSLProfile rank_3d", ""),
        ("boardsize 19", ""),
        ("clear_board", ""),
        ("komi 7.5", ""),
    ];
    for &(expected, reply) in setup.iter().chain(turns) {
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert_eq!(line.trim(), expected);
        if reply == "DROP" {
            return;
        }
        peer.write_all(format!("= {reply}\r\n\r\n").as_bytes())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn replay_after_lost_move_and_partial_undo_preserves_turn_and_rank() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string().parse().unwrap();
    let remote = Remote { address, rank: 3 };
    let server = async {
        connection(&listener, &[("play b D4", ""), ("genmove w", "DROP")]).await;
        // The automatic retry also fails. Leave the position available to retry by hand.
        connection(&listener, &[("play b D4", "DROP")]).await;
        connection(
            &listener,
            &[
                ("play b D4", ""),
                ("genmove w", "Q16"),
                ("undo", ""),
                ("undo", "DROP"),
            ],
        )
        .await;
        connection(
            &listener,
            &[
                ("play b D4", ""),
                ("play w Q16", ""),
                ("undo", ""),
                ("undo", ""),
                ("play b pass", ""),
                ("genmove w", "Resign"),
            ],
        )
        .await;
    };
    let client = async {
        let mut state = Offline::new(true);
        // Already saved, so no writes to the user's settings directory.
        state.opponent = Opponent::Remote(Some(remote));
        let mut ui = vec![];
        state
            .action(
                Intent::StartRemote {
                    host: address.ip().to_string(),
                    port: address.port().into(),
                    color: 1,
                    rank: 3,
                },
                &mut ui,
            )
            .unwrap();
        state.reply(&mut ui).await.unwrap();
        assert_eq!(state.game.as_ref().unwrap().names[1], "KataGo · 3d");
        state.action(Intent::Play { point: 288 }, &mut ui).unwrap();
        state.reply(&mut ui).await.unwrap();
        assert!(state.recovering && state.busy());
        state.reply(&mut ui).await.unwrap();
        assert!(state.disconnected());
        state.action(Intent::Pass, &mut ui).unwrap();
        assert_eq!(state.game.as_ref().unwrap().board.history(), &[Some(288)]);
        state.action(Intent::Reconnect, &mut ui).unwrap();
        state.reply(&mut ui).await.unwrap();
        let game = state.game.as_ref().unwrap();
        assert!(game.my_turn());
        assert_eq!(game.board.history(), &[Some(288), Some(72)]);
        state
            .action(Intent::RequestUndo { number: 2 }, &mut ui)
            .unwrap();
        state.reply(&mut ui).await.unwrap();
        assert_eq!(state.game.as_ref().unwrap().board.history().len(), 2);
        state.reply(&mut ui).await.unwrap();
        assert!(state.game.as_ref().unwrap().board.history().is_empty());
        state.action(Intent::Pass, &mut ui).unwrap();
        state.reply(&mut ui).await.unwrap();
        let game = state.game.unwrap();
        assert_eq!(game.phase, Phase::Finished);
        assert_eq!(game.result, "Black wins · Resignation");
        assert_eq!(game.board.history(), &[None]);
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}
