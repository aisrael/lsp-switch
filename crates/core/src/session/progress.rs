//! Progress tokens. Two clients can choose the same token, so the backend gets a token that
//! holds the request ID of the session.

use serde_json::Value;

const PREFIX: &str = "lsp-switch/";

/// The members with a token in the parameters of a request.
const MEMBERS: [&str; 2] = ["workDoneToken", "partialResultToken"];

/// The tokens that the client chose for one request, in the order of [`MEMBERS`].
pub(super) type Tokens = [Option<Value>; 2];

/// Replaces the tokens in `params` and returns the tokens of the client.
pub(super) fn replace_tokens(params: Option<&mut Value>, request: i64) -> Tokens {
    let mut tokens = Tokens::default();
    if let Some(params) = params {
        for (index, member) in MEMBERS.iter().enumerate() {
            if let Some(token) = params.get_mut(member).filter(|token| !token.is_null()) {
                tokens[index] = Some(std::mem::replace(token, backend_token(request, index)));
            }
        }
    }
    tokens
}

/// The token that the backend knows.
pub(super) fn backend_token(request: i64, index: usize) -> Value {
    format!("{PREFIX}{request}/{index}").into()
}

/// Whether [`backend_token`] made this token.
pub(super) fn is_backend_token(token: &Value) -> bool {
    token
        .as_str()
        .is_some_and(|token| token.starts_with(PREFIX))
}

/// Returns the request ID and the index in [`Tokens`] from a token of [`backend_token`].
pub(super) fn parse_backend_token(token: &Value) -> Option<(i64, usize)> {
    let (request, index) = token.as_str()?.strip_prefix(PREFIX)?.split_once('/')?;
    Some((request.parse().ok()?, index.parse().ok()?))
}
