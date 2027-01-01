//! Domain types and ports of `lsp-switch`. This crate does no I/O (ADR 004).
//!
//! The core is a synchronous state machine (ADR 006). An inbound adapter gives each [`Event`] to
//! the [`SessionPort`], which returns a list of [`Action`]s. The task that owns the core runs each
//! action through an outbound port in [`ports`]. An outbound port never blocks and returns no
//! data: a result comes back later as another event.

pub mod event;
pub mod id;
pub mod ports;
pub mod router;
pub mod session;

pub use event::Action;
pub use event::Event;
pub use ports::SessionPort;
pub use session::Session;
