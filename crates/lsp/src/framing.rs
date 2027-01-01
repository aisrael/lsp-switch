//! The LSP base protocol: a header part with `Content-Length`, an empty line, then the body.

/// The largest header part, with its empty line, that a decoder accepts.
pub const MAX_HEADER_LEN: usize = 8 * 1024;

/// The largest body that a decoder accepts by default.
pub const MAX_BODY_LEN: usize = 64 * 1024 * 1024;

const HEADER_END: &[u8] = b"\r\n\r\n";

/// Why a byte stream is not valid LSP framing.
///
/// After such an error the start of the next frame is unknown, so the connection must be closed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// The header part is longer than [`MAX_HEADER_LEN`].
    #[error("header part is longer than {MAX_HEADER_LEN} bytes")]
    HeaderTooLong,
    /// A header line is not `Name: value`.
    #[error("malformed header line")]
    MalformedHeader,
    /// There is no `Content-Length` header.
    #[error("no Content-Length header")]
    MissingLength,
    /// There is more than one `Content-Length` header.
    #[error("more than one Content-Length header")]
    DuplicateLength,
    /// The `Content-Length` value is not a decimal number.
    #[error("invalid Content-Length value")]
    InvalidLength,
    /// The body is longer than the limit of the decoder.
    #[error("body of {length} bytes is longer than the limit of {limit} bytes")]
    BodyTooLong {
        /// The length from the header.
        length: usize,
        /// The limit of the decoder.
        limit: usize,
    },
}

/// Returns `body` as one frame.
pub fn encode_frame(body: &[u8]) -> Vec<u8> {
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(body);
    frame
}

/// Splits a byte stream into frame bodies. The bytes can arrive in parts of any size.
///
/// Call [`push`](Self::push) with new bytes, then call [`next_frame`](Self::next_frame) until it
/// returns `Ok(None)`.
#[derive(Debug)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    max_body_len: usize,
    error: Option<FrameError>,
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::with_max_body_len(MAX_BODY_LEN)
    }
}

impl FrameDecoder {
    /// Makes a decoder with the default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes a decoder that accepts bodies of at most `max_body_len` bytes.
    pub fn with_max_body_len(max_body_len: usize) -> Self {
        Self {
            buffer: Vec::new(),
            max_body_len,
            error: None,
        }
    }

    /// Adds bytes from the stream. A decoder that has failed ignores them.
    pub fn push(&mut self, bytes: &[u8]) {
        if self.error.is_none() {
            self.buffer.extend_from_slice(bytes);
        }
    }

    /// Returns the body of the next complete frame, or `None` if more bytes are necessary.
    ///
    /// After an error, each later call returns the same error.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.decode().inspect_err(|error| {
            self.error = Some(error.clone());
            self.buffer = Vec::new();
        })
    }

    /// Whether the decoder holds bytes of a frame that is not complete.
    ///
    /// If this is true when the stream ends, the stream was cut off.
    pub fn has_partial_frame(&self) -> bool {
        !self.buffer.is_empty()
    }

    fn decode(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        let searched = &self.buffer[..self.buffer.len().min(MAX_HEADER_LEN)];
        let Some(end) = searched
            .windows(HEADER_END.len())
            .position(|window| window == HEADER_END)
        else {
            if self.buffer.len() >= MAX_HEADER_LEN {
                return Err(FrameError::HeaderTooLong);
            }
            return Ok(None);
        };

        let length = content_length(&self.buffer[..end])?;
        if length > self.max_body_len {
            return Err(FrameError::BodyTooLong {
                length,
                limit: self.max_body_len,
            });
        }

        let body_start = end + HEADER_END.len();
        if self.buffer.len() - body_start < length {
            return Ok(None);
        }
        let body = self.buffer[body_start..body_start + length].to_vec();
        self.buffer.drain(..body_start + length);
        Ok(Some(body))
    }
}

/// Reads `Content-Length` from a header part. Other headers, such as `Content-Type`, are ignored.
fn content_length(header: &[u8]) -> Result<usize, FrameError> {
    let header = std::str::from_utf8(header).map_err(|_| FrameError::MalformedHeader)?;
    let mut length = None;
    for line in header.split("\r\n") {
        let (name, value) = line.split_once(':').ok_or(FrameError::MalformedHeader)?;
        if !name.eq_ignore_ascii_case("Content-Length") {
            continue;
        }
        let value = value.trim_matches([' ', '\t']);
        // `parse` alone would also accept a leading `+`.
        if !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(FrameError::InvalidLength);
        }
        let value = value.parse().map_err(|_| FrameError::InvalidLength)?;
        if length.replace(value).is_some() {
            return Err(FrameError::DuplicateLength);
        }
    }
    length.ok_or(FrameError::MissingLength)
}

#[cfg(test)]
mod tests {
    use super::FrameDecoder;
    use super::FrameError;
    use super::MAX_HEADER_LEN;
    use super::encode_frame;

    fn first_result(bytes: &[u8]) -> Result<Option<Vec<u8>>, FrameError> {
        let mut decoder = FrameDecoder::new();
        decoder.push(bytes);
        decoder.next_frame()
    }

    #[test]
    fn decodes_frames_split_at_every_position() {
        let mut stream = encode_frame(b"first");
        stream.extend(encode_frame("zwei \u{e4}".as_bytes()));
        for split in 0..=stream.len() {
            let mut decoder = FrameDecoder::new();
            let mut frames = Vec::new();
            for part in [&stream[..split], &stream[split..]] {
                decoder.push(part);
                while let Some(frame) = decoder.next_frame().unwrap() {
                    frames.push(frame);
                }
            }
            assert_eq!(frames, [b"first".as_slice(), "zwei \u{e4}".as_bytes()]);
            assert!(!decoder.has_partial_frame());
        }
    }

    #[test]
    fn reports_a_cut_off_frame() {
        let frame = encode_frame(b"body");
        let mut decoder = FrameDecoder::new();
        decoder.push(&frame[..frame.len() - 1]);
        assert_eq!(decoder.next_frame(), Ok(None));
        assert!(decoder.has_partial_frame());
    }

    #[test]
    fn accepts_other_headers_and_any_case() {
        let frame = b"Content-Type: application/vscode-jsonrpc\r\ncontent-length:2\r\n\r\n{}";
        assert_eq!(first_result(frame), Ok(Some(b"{}".to_vec())));
    }

    #[test]
    fn accepts_an_empty_body() {
        assert_eq!(first_result(&encode_frame(b"")), Ok(Some(Vec::new())));
    }

    #[test]
    fn rejects_bad_headers() {
        let cases: [(&[u8], FrameError); 8] = [
            (b"nonsense\r\n\r\n", FrameError::MalformedHeader),
            (b"X: \xff\r\n\r\n", FrameError::MalformedHeader),
            (b"Content-Type: x\r\n\r\n", FrameError::MissingLength),
            (b"Content-Length: \r\n\r\n", FrameError::InvalidLength),
            (b"Content-Length: +2\r\n\r\n", FrameError::InvalidLength),
            (b"Content-Length: -2\r\n\r\n", FrameError::InvalidLength),
            (
                b"Content-Length: 99999999999999999999999\r\n\r\n",
                FrameError::InvalidLength,
            ),
            (
                b"Content-Length: 1\r\nContent-Length: 1\r\n\r\n",
                FrameError::DuplicateLength,
            ),
        ];
        for (bytes, error) in cases {
            assert_eq!(first_result(bytes), Err(error), "{bytes:?}");
        }
    }

    #[test]
    fn rejects_a_header_without_end() {
        let bytes = vec![b'a'; MAX_HEADER_LEN];
        assert_eq!(first_result(&bytes), Err(FrameError::HeaderTooLong));
    }

    #[test]
    fn rejects_a_large_body_before_it_arrives() {
        let mut decoder = FrameDecoder::with_max_body_len(4);
        decoder.push(b"Content-Length: 5\r\n\r\n");
        let error = FrameError::BodyTooLong {
            length: 5,
            limit: 4,
        };
        assert_eq!(decoder.next_frame(), Err(error));
    }

    #[test]
    fn stays_failed_after_an_error() {
        let mut decoder = FrameDecoder::new();
        decoder.push(b"nonsense\r\n\r\n");
        assert_eq!(decoder.next_frame(), Err(FrameError::MalformedHeader));
        decoder.push(&encode_frame(b"good"));
        assert_eq!(decoder.next_frame(), Err(FrameError::MalformedHeader));
    }
}
