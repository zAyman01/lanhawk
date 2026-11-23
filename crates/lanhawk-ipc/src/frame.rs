//! Length-prefixed JSON frames: 4-byte little-endian length, then the body.

use serde::{Serialize, de::DeserializeOwned};
use std::io::{self, ErrorKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest accepted frame body (1 MiB).
pub const MAX_FRAME: u32 = 1 << 20;

pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(
    w: &mut W,
    msg: &T,
) -> io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    let len = u32::try_from(body.len())
        .ok()
        .filter(|&l| l <= MAX_FRAME)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "frame too large"))?;
    w.write_all(&len.to_le_bytes()).await?;
    w.write_all(&body).await?;
    w.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len);
    // Checked before allocating so a hostile length cannot exhaust memory.
    if len > MAX_FRAME {
        return Err(io::Error::new(ErrorKind::InvalidData, "frame too large"));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ClientMsg, Command};
    use proptest::prelude::*;
    use std::io::ErrorKind;
    use tokio::io::AsyncWriteExt;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    }

    #[test]
    fn frame_roundtrip() {
        rt().block_on(async {
            let (mut a, mut b) = tokio::io::duplex(4096);
            let msg = ClientMsg::Request {
                id: 7,
                command: Command::ListDevices,
            };
            write_frame(&mut a, &msg).await.unwrap();
            let got: ClientMsg = read_frame(&mut b).await.unwrap();
            assert_eq!(got, msg);
        });
    }

    #[test]
    fn oversized_frame_rejected_without_alloc() {
        rt().block_on(async {
            let (mut a, mut b) = tokio::io::duplex(64);
            a.write_all(&u32::MAX.to_le_bytes()).await.unwrap();
            let err = read_frame::<_, ClientMsg>(&mut b).await.unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidData);
        });
    }

    #[test]
    fn truncated_frame_errors() {
        rt().block_on(async {
            let (mut a, mut b) = tokio::io::duplex(64);
            a.write_all(&10u32.to_le_bytes()).await.unwrap();
            a.write_all(b"{\"ty").await.unwrap();
            drop(a);
            let err = read_frame::<_, ClientMsg>(&mut b).await.unwrap_err();
            assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
        });
    }

    #[test]
    fn garbage_json_is_invalid_data() {
        rt().block_on(async {
            let (mut a, mut b) = tokio::io::duplex(64);
            a.write_all(&3u32.to_le_bytes()).await.unwrap();
            a.write_all(b"abc").await.unwrap();
            let err = read_frame::<_, ClientMsg>(&mut b).await.unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidData);
        });
    }

    proptest! {
        #[test]
        fn read_frame_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
            rt().block_on(async {
                let mut r = bytes.as_slice();
                let _ = read_frame::<_, ClientMsg>(&mut r).await;
            });
        }
    }
}
