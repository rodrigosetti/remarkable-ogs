use super::*;
use crate::{
    gtp::{Options, Style},
    session::Session,
};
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
    let valid = Options::default();
    for (host, port, options) in [
        ("0.0.0.0", 19190, valid),
        ("203.0.113.1", 19190, valid),
        ("192.168.0.256", 19190, valid),
        ("192.168.0.1", 0, valid),
        ("192.168.0.1", 65536, valid),
        ("192.168.0.1", 19190, Options { rank: -21, ..valid }),
        ("192.168.0.1", 19190, Options { rank: 0, ..valid }),
        ("192.168.0.1", 19190, Options { rank: 10, ..valid }),
        (
            "192.168.0.1",
            19190,
            Options {
                year: 1799,
                ..valid
            },
        ),
        (
            "192.168.0.1",
            19190,
            Options {
                year: 2024,
                ..valid
            },
        ),
        ("192.168.0.1", 19190, Options { color: 3, ..valid }),
    ] {
        session.intent(
            Intent::StartRemote {
                host: host.into(),
                port,
                options,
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
            "play\ngenmove\nundo\nfinal_status_list\nkata-get-models\nkata-set-param\nkata-set-rules",
        ),
        ("kata-set-rules aga", ""),
        ("kata-get-models", r#"[{},{"usesHumanSLProfile":true}]"#),
        ("kata-set-param humanSLProfile rank_3d", ""),
        ("kata-set-param humanSLChosenMoveIgnorePass true", ""),
        ("kata-set-param humanSLChosenMoveProp 1", ""),
        ("kata-set-param chosenMoveTemperatureEarly 0.85", ""),
        ("kata-set-param chosenMoveTemperature 0.7", ""),
        ("kata-set-param allowResignation true", ""),
        ("kata-set-param maxTime 5", ""),
        ("kata-set-param ponderingEnabled true", ""),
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
    let options = Options {
        opponent: Style::Modern,
        rank: 3,
        ..Options::default()
    };
    let remote = Remote { address, options };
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
                    options,
                },
                &mut ui,
            )
            .unwrap();
        state.reply(&mut ui).await.unwrap();
        assert_eq!(state.game.as_ref().unwrap().names[1], "KataGo · Modern 3d");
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
