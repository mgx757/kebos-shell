//! Frames on the MCP pipe: a little-endian length, then that much JSON. A frame
//! over [`MAX_FRAME`] is refused before any of it is read, and a parse error is
//! never passed on, because serde quotes the text it refused.
use serde::{de::DeserializeOwned, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest frame either side sends or accepts.
pub const MAX_FRAME: usize = 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The pipe closed or failed.
    Closed,
    /// A length of 0 or over [`MAX_FRAME`].
    Size,
    /// The bytes are not a message of the expected type.
    Invalid,
}

pub async fn send<T: Serialize>(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &T,
) -> Result<(), FrameError> {
    let bytes = serde_json::to_vec(message).map_err(|_| FrameError::Invalid)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(FrameError::Size);
    }
    let closed = |_: io::Error| FrameError::Closed;
    writer
        .write_u32_le(bytes.len() as u32)
        .await
        .map_err(closed)?;
    writer.write_all(&bytes).await.map_err(closed)?;
    writer.flush().await.map_err(closed)
}

pub async fn receive<T: DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> Result<T, FrameError> {
    let closed = |_: io::Error| FrameError::Closed;
    let length = reader.read_u32_le().await.map_err(closed)? as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(FrameError::Size);
    }
    let mut bytes = vec![0u8; length];
    reader.read_exact(&mut bytes).await.map_err(closed)?;
    serde_json::from_slice(&bytes).map_err(|_| FrameError::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::protocol::Request;
    use proptest::{collection::vec, prelude::*};

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn a_frame_over_the_cap_is_refused_unread() {
        let mut bytes = (MAX_FRAME as u32 + 1).to_le_bytes().to_vec();
        bytes.extend_from_slice(b"{}");
        let result = block_on(receive::<Request>(&mut bytes.as_slice()));
        assert_eq!(result.unwrap_err(), FrameError::Size);
        let zero = 0u32.to_le_bytes();
        let result = block_on(receive::<Request>(&mut zero.as_slice()));
        assert_eq!(result.unwrap_err(), FrameError::Size);
    }

    #[test]
    fn a_message_over_the_cap_is_not_sent() {
        let message = Request::Call {
            id: 1,
            tool: "x".repeat(MAX_FRAME),
            args: serde_json::Value::Null,
        };
        let mut out = Vec::new();
        assert_eq!(
            block_on(send(&mut out, &message)).unwrap_err(),
            FrameError::Size
        );
        assert!(out.is_empty());
    }

    #[test]
    fn a_message_round_trips() {
        let message = Request::Call {
            id: 7,
            tool: "list_sessions".into(),
            args: serde_json::json!({"a": 1}),
        };
        let mut out = Vec::new();
        block_on(send(&mut out, &message)).unwrap();
        let back: Request = block_on(receive(&mut out.as_slice())).unwrap();
        assert_eq!(back, message);
    }

    proptest! {
        #[test]
        fn any_bytes_give_a_message_or_an_error(bytes in vec(any::<u8>(), 0..2048)) {
            let _ = block_on(receive::<Request>(&mut bytes.as_slice()));
        }

        #[test]
        fn a_declared_length_is_checked_before_reading(length in any::<u32>(), body in vec(any::<u8>(), 0..64)) {
            let mut bytes = length.to_le_bytes().to_vec();
            bytes.extend_from_slice(&body);
            let result = block_on(receive::<Request>(&mut bytes.as_slice()));
            if length == 0 || length as usize > MAX_FRAME {
                prop_assert_eq!(result.unwrap_err(), FrameError::Size);
            } else {
                prop_assert!(result.is_err());
            }
        }
    }
}
