//! Built only for the Qt acceptance runner. No OAuth, user secrets, DNS or live routes.
use anyhow::{Result, ensure};
use goban_ogs::{Event, Request};
use std::env;
use tokio::sync::mpsc::{Receiver, Sender};
use tokio_tungstenite::connect_async;

pub async fn run(mut requests: Receiver<Request>, events: Sender<Event>) -> Result<()> {
    let port: u16 = env::var("GOBAN_TEST_PORT")?.parse()?;
    let id: u64 = env::var("GOBAN_TEST_PLAYER")?.parse()?;
    ensure!(matches!(id, 7 | 9));
    ensure!(matches!(requests.recv().await, Some(Request::Login)));
    // Permit one deliberate lost-ack disconnect, then require a clean finish.
    for generation in 1..=2 {
        let (socket, _) = connect_async(format!("ws://127.0.0.1:{port}/{id}")).await?;
        goban_ogs::serve(socket, "loopback", id, generation, &mut requests, &events).await?;
        if requests.is_closed() {
            return Ok(());
        }
        events.send(Event::Disconnected).await?;
    }
    anyhow::bail!("Unexpected second disconnect")
}
