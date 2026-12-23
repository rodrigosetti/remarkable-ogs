#[cfg(feature = "acceptance")]
mod acceptance;
mod game;
mod gtp;
mod ipc;
mod offline;
#[cfg(test)]
mod replay;
mod score;
mod session;
mod settings;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use session::Session;
use std::{
    env,
    future::pending,
    path::Path,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, time::sleep};

async fn timer(delay: Option<u64>) {
    match delay {
        Some(ms) => sleep(Duration::from_millis(ms)).await,
        None => pending().await,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let path = env::args_os()
        .nth(1)
        .context("Expected an AppLoad socket path")?;
    let mode = env::var("GOBAN_MODE").unwrap_or_else(|_| "live".into());
    anyhow::ensure!(
        (mode == "acceptance") == cfg!(feature = "acceptance"),
        "Acceptance mode requires the isolated test build and vice versa"
    );
    let simulated = mode == "probe";
    let local = mode == "dev" || simulated;
    let stream = cfg!(target_os = "macos") || env::var_os("GOBAN_HOST").is_some();
    let (reader, mut writer) = ipc::connect(Path::new(&path), stream).await?.into_split();
    let (input, mut frames) = mpsc::channel(16);
    tokio::spawn(ipc::read(reader, input));
    let (out, requests) = mpsc::channel(32);
    let (events, mut incoming) = mpsc::channel(64);
    let worker = (!local).then(|| {
        #[cfg(feature = "acceptance")]
        let task = tokio::spawn(acceptance::run(requests, events));
        #[cfg(not(feature = "acceptance"))]
        let task = tokio::spawn(async move {
            goban_ogs::run(requests, events).await;
            Ok::<_, anyhow::Error>(())
        });
        task
    });
    let mut session = Session::new(local);
    let start = Instant::now();
    let mut fake = 0;
    let mut wakes = 0_u64;
    let mut started = false;
    loop {
        let elapsed =
            || u64::try_from(start.elapsed().as_millis()).expect("elapsed milliseconds fit in u64");
        let delay = if simulated {
            None
        } else {
            session.delay(elapsed())
        };
        tokio::select! {
            msg=frames.recv()=>{
                let Some((kind,body))=msg else {break};
                let now=if simulated {fake}else{elapsed()};
                match kind {
                    -2 if !started=>{started=true;session.start(now);}
                    1 if started=>{
                        let Ok(data)=serde_json::from_slice::<Value>(&body) else {continue};
                        if simulated && data["action"]=="advance" {
                            let end=fake+data["ms"].as_u64().unwrap_or(0).min(120_000);
                            while let Some(ms)=session.delay(fake) {
                                if fake+ms>end {break;}
                                fake+=ms;wakes+=1;session.wake(fake);
                            }
                            fake=end;
                            session.ui.push(json!({"kind":"metrics","elapsed":fake,"wakeups":wakes}));
                        }else if simulated && data["action"]=="connection" {
                            session.online=data["online"]==true;session.status();
                        }else {session.input(data,now);}
                    }
                    _=>continue
                }
            }
            Some(event)=incoming.recv(),if !local=>session.event(event,elapsed()),
            ()=session.engine_reply()=>{}
            ()=timer(delay)=>{wakes+=1;session.wake(elapsed());}
        }
        for frame in session.ui.drain(..) {
            ipc::write(&mut writer, &frame).await?;
        }
        for request in session.requests.drain(..) {
            out.send(request).await.context("OGS worker stopped")?;
        }
    }
    if let Some(worker) = worker {
        // Let the connected worker send a close frame before the runtime exits.
        // Never hold AppLoad open waiting for an in-flight login or HTTP call.
        drop(out);
        if let Ok(joined) = tokio::time::timeout(Duration::from_secs(1), worker).await {
            joined??;
        }
    } else {
        eprintln!("Goban backend: {wakes} timer wakes, clean exit");
    }
    Ok(())
}
