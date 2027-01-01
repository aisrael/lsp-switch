//! The JSON-RPC and LSP error codes that `lsp-switch` uses.

/// The message is not allowed now, for example a request after `shutdown`.
pub const INVALID_REQUEST: i64 = -32600;
/// The receiver does not know the method.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// The receiver failed.
pub const INTERNAL_ERROR: i64 = -32603;
/// A request came before `initialize` was complete.
pub const SERVER_NOT_INITIALIZED: i64 = -32002;
/// The request is correct, but it failed.
pub const REQUEST_FAILED: i64 = -32803;
/// The client cancelled the request.
pub const REQUEST_CANCELLED: i64 = -32800;
