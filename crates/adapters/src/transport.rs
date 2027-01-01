//! LSP messages on byte streams.

use std::io;
use std::time::Duration;

use lsp_switch_lsp::FrameDecoder;
use lsp_switch_lsp::Message;
use lsp_switch_lsp::encode_frame;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWrite;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tracing::warn;

/// Reads messages from a byte stream.
pub(crate) struct MessageReader<R> {
    input: R,
    decoder: FrameDecoder,
    buffer: Vec<u8>,
}

impl<R: AsyncRead + Unpin> MessageReader<R> {
    pub(crate) fn new(input: R) -> Self {
        Self {
            input,
            decoder: FrameDecoder::new(),
            buffer: vec![0; 64 * 1024],
        }
    }

    /// Returns the next message, or `None` at the end of the stream.
    ///
    /// A frame that is not a message is skipped with a warning. An error is final.
    pub(crate) async fn next(&mut self) -> io::Result<Option<Message>> {
        loop {
            while let Some(body) = self
                .decoder
                .next_frame()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
            {
                match Message::from_slice(&body) {
                    Ok(message) => return Ok(Some(message)),
                    Err(error) => warn!("skipped a frame: {error}"),
                }
            }
            match self.input.read(&mut self.buffer).await? {
                0 if self.decoder.has_partial_frame() => {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                0 => return Ok(None),
                read => self.decoder.push(&self.buffer[..read]),
            }
        }
    }
}

/// Writes the messages from `queue` until the queue closes. Then it closes `output`.
///
/// Fails with [`io::ErrorKind::TimedOut`] if the receiver does not read one message in `limit`.
pub(crate) async fn write_messages(
    mut output: impl AsyncWrite + Unpin,
    mut queue: mpsc::Receiver<Message>,
    limit: Duration,
) -> io::Result<()> {
    while let Some(message) = queue.recv().await {
        let frame = encode_frame(&message.to_vec());
        timeout(limit, async {
            output.write_all(&frame).await?;
            output.flush().await
        })
        .await??;
    }
    output.shutdown().await
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::time::Duration;

    use lsp_switch_lsp::Message;
    use lsp_switch_lsp::encode_frame;
    use tokio::sync::mpsc;

    use super::MessageReader;
    use super::write_messages;

    fn notification(method: &str) -> Message {
        Message::Notification {
            method: method.into(),
            params: None,
        }
    }

    #[tokio::test]
    async fn skips_a_frame_that_is_not_a_message() {
        let mut stream = encode_frame(b"[]");
        stream.extend(encode_frame(&notification("a").to_vec()));
        let mut reader = MessageReader::new(stream.as_slice());
        assert_eq!(reader.next().await.unwrap(), Some(notification("a")));
        assert_eq!(reader.next().await.unwrap(), None);
    }

    #[tokio::test]
    async fn fails_on_bad_framing_and_on_a_cut_off_stream() {
        for (stream, kind) in [
            (b"nonsense\r\n\r\n".as_slice(), io::ErrorKind::InvalidData),
            (b"Content-Length: 9\r\n\r\n{", io::ErrorKind::UnexpectedEof),
        ] {
            let error = MessageReader::new(stream).next().await.unwrap_err();
            assert_eq!(error.kind(), kind);
        }
    }

    #[tokio::test]
    async fn gives_up_on_a_receiver_that_does_not_read() {
        let (output, _input) = tokio::io::duplex(8);
        let (queue, messages) = mpsc::channel(1);
        queue
            .try_send(notification("too long for 8 bytes"))
            .unwrap();
        let error = write_messages(output, messages, Duration::from_millis(10))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
