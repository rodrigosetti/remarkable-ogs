//! Built only for the Qt acceptance runner. No OAuth, user secrets, DNS or live routes.
use anyhow::{Result, ensure};
use goban_ogs::{Event, Request, SocketExit};
use std::env;
use tokio::sync::mpsc::{Receiver, Sender};
use tokio_tungstenite::connect_async;

pub async fn run(mut requests: Receiver<Request>, events: Sender<Event>) -> Result<()> {
    let port: u16 = env::var("GOBAN_TEST_PORT")?.parse()?;
    let overview_port = env::var("GOBAN_TEST_OVERVIEW_PORT")
        .ok()
        .map(|port| port.parse::<u16>())
        .transpose()?;
    let id: u64 = env::var("GOBAN_TEST_PLAYER")?.parse()?;
    ensure!(matches!(id, 7 | 9));
    let mut generation = 0;
    while let Some(request) = requests.recv().await {
        if matches!(request, Request::Overview { .. }) {
            continue;
        }
        ensure!(matches!(request, Request::Login));
        // Permit one deliberate lost-ack disconnect per sign-in.
        for attempt in 0..=1 {
            generation += 1;
            let (socket, _) = connect_async(format!("ws://127.0.0.1:{port}/{id}")).await?;
            let exit = goban_ogs::serve(
                socket,
                "loopback",
                id,
                generation,
                overview_port,
                &mut requests,
                &events,
            )
            .await?;
            if requests.is_closed() {
                return Ok(());
            }
            if exit == SocketExit::Logout {
                events.send(Event::LoginRequired(String::new())).await?;
                break;
            }
            ensure!(attempt == 0, "Unexpected second disconnect");
            events.send(Event::Disconnected).await?;
        }
    }
    Ok(())
}
