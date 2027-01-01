//! LSP framing and JSON-RPC messages.
//!
//! This crate does no I/O (ADR 004). An adapter reads bytes from its transport, gives them to a
//! [`FrameDecoder`], and parses each frame with [`Message::from_slice`].

pub mod error_code;
mod framing;
mod message;

pub use framing::FrameDecoder;
pub use framing::FrameError;
pub use framing::MAX_BODY_LEN;
pub use framing::MAX_HEADER_LEN;
pub use framing::encode_frame;
pub use message::Id;
pub use message::Message;
pub use message::MessageError;
pub use message::ResponseError;
