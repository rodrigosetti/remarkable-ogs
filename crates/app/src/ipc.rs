use anyhow::{Result, ensure};
use serde_json::Value;
use socket2::{Domain, SockAddr, Socket, Type};
use std::{io, path::Path, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::mpsc,
};

const LIMIT: usize = 10 * 1024 * 1024;

pub async fn connect(path: &Path, stream: bool) -> Result<UnixStream> {
    let address = SockAddr::unix(path)?;
    // AppLoad starts its listener on a separate thread before spawning us.
    for attempt in 0..=20 {
        #[cfg(target_os = "linux")]
        let kind = if stream {
            Type::STREAM
        } else {
            Type::SEQPACKET
        };
        #[cfg(not(target_os = "linux"))]
        let kind = {
            ensure!(stream, "SEQPACKET requires Linux");
            Type::STREAM
        };
        let socket = Socket::new(Domain::UNIX, kind, None)?;
        match socket.connect(&address) {
            Ok(()) => {
                socket.set_nonblocking(true)?;
                return Ok(UnixStream::from_std(socket.into())?);
            }
            Err(e)
                if attempt < 20
                    && matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) =>
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}

async fn receive(reader: &mut (impl AsyncRead + Unpin)) -> Result<(i32, Vec<u8>)> {
    let mut header = [0; 8];
    reader.read_exact(&mut header).await?;
    let kind = i32::from_ne_bytes(header[..4].try_into()?);
    let len = u32::from_ne_bytes(header[4..].try_into()?) as usize;
    ensure!(len <= LIMIT, "oversized AppLoad frame");
    let mut payload = vec![0; len];
    reader.read_exact(&mut payload).await?;
    Ok((kind, payload))
}

// Keep the reader alive across select! cancellations, even mid-header.
pub async fn read(mut reader: tokio::net::unix::OwnedReadHalf, tx: mpsc::Sender<(i32, Vec<u8>)>) {
    while let Ok(frame) = receive(&mut reader).await {
        if frame.0 == -1 || (frame.0 == -3 && frame.1 == b"0") || tx.send(frame).await.is_err() {
            break;
        }
    }
}

pub async fn write(writer: &mut tokio::net::unix::OwnedWriteHalf, message: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(message)?;
    ensure!(bytes.len() <= LIMIT, "oversized UI message");
    let mut header = [0; 8];
    header[..4].copy_from_slice(&101_i32.to_ne_bytes());
    header[4..].copy_from_slice(&u32::try_from(bytes.len())?.to_ne_bytes());
    // These MUST be two writes: on Linux each is a separate SEQPACKET record.
    writer.write_all(&header).await?;
    writer.write_all(&bytes).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn partial_reads_and_invalid_lengths() {
        let (mut tx, mut rx) = tokio::io::duplex(1);
        tokio::spawn(async move {
            for n in [1_i32, 3] {
                tx.write_all(&n.to_ne_bytes()).await.unwrap();
            }
            tx.write_all(b"abc").await.unwrap();
            tx.write_all(&[255; 8]).await.unwrap();
        });
        assert_eq!(receive(&mut rx).await.unwrap(), (1, b"abc".to_vec()));
        assert!(
            receive(&mut rx)
                .await
                .unwrap_err()
                .to_string()
                .contains("oversized")
        );
    }
}
