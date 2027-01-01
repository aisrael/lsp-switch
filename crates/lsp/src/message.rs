//! JSON-RPC 2.0 messages, as LSP uses them.
//!
//! `params`, `result` and error `data` stay JSON values (ADR 003). A member with the value `null`
//! is kept apart from a member that is absent. Unknown top-level members are dropped. LSP does not
//! use batches, so a JSON array is not a message.

use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;

/// A request ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    /// A numeric ID.
    Number(i64),
    /// A text ID. It is not equal to a numeric ID with the same digits.
    String(String),
}

/// The `error` member of a response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResponseError {
    /// The error code.
    pub code: i64,
    /// A short description.
    pub message: String,
    /// Optional details.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub data: Option<Value>,
}

/// Keeps `"data": null` as `Some(Value::Null)`.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// One JSON-RPC message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A call that expects a response.
    Request {
        /// The ID that the response repeats.
        id: Id,
        /// The method name.
        method: String,
        /// The parameters.
        params: Option<Value>,
    },
    /// A message that expects no response.
    Notification {
        /// The method name.
        method: String,
        /// The parameters.
        params: Option<Value>,
    },
    /// The answer to a request.
    Response {
        /// The ID of the request. `None` is a `null` ID: the sender could not read the request.
        id: Option<Id>,
        /// The `result` or the `error`.
        outcome: Result<Value, ResponseError>,
    },
}

/// Why a frame body is not a message. The connection stays usable, because framing is not affected.
#[derive(Debug, thiserror::Error)]
pub enum MessageError {
    /// The body is not JSON.
    #[error("body is not valid JSON")]
    Json(#[from] serde_json::Error),
    /// The body is JSON, but not a JSON-RPC 2.0 message.
    #[error("not a JSON-RPC 2.0 message: {0}")]
    Invalid(&'static str),
}

impl Message {
    /// Parses a frame body.
    pub fn from_slice(body: &[u8]) -> Result<Self, MessageError> {
        let Value::Object(mut members) = serde_json::from_slice(body)? else {
            return Err(MessageError::Invalid("not an object"));
        };
        if members.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(MessageError::Invalid("`jsonrpc` is not \"2.0\""));
        }
        match members.remove("method") {
            Some(Value::String(method)) => {
                let params = members.remove("params");
                match members.remove("id") {
                    Some(id) => Ok(Self::Request {
                        id: parse_id(id)?,
                        method,
                        params,
                    }),
                    None => Ok(Self::Notification { method, params }),
                }
            }
            Some(_) => Err(MessageError::Invalid("`method` is not a string")),
            None => parse_response(members),
        }
    }

    /// Returns the message as a frame body. Use [`encode_frame`](crate::encode_frame) to frame it.
    pub fn to_vec(&self) -> Vec<u8> {
        let mut members = Map::new();
        members.insert("jsonrpc".into(), "2.0".into());
        match self {
            Self::Request { id, method, params } => {
                members.insert("id".into(), id_value(Some(id)));
                members.insert("method".into(), method.as_str().into());
                members.extend(params.clone().map(|params| ("params".into(), params)));
            }
            Self::Notification { method, params } => {
                members.insert("method".into(), method.as_str().into());
                members.extend(params.clone().map(|params| ("params".into(), params)));
            }
            Self::Response { id, outcome } => {
                members.insert("id".into(), id_value(id.as_ref()));
                match outcome {
                    Ok(result) => members.insert("result".into(), result.clone()),
                    Err(error) => members.insert("error".into(), error_value(error)),
                };
            }
        }
        Value::Object(members).to_string().into_bytes()
    }
}

fn parse_id(id: Value) -> Result<Id, MessageError> {
    serde_json::from_value(id)
        .map_err(|_| MessageError::Invalid("`id` is not an integer or a string"))
}

fn parse_response(mut members: Map<String, Value>) -> Result<Message, MessageError> {
    let id = match members.remove("id") {
        Some(Value::Null) => None,
        Some(id) => Some(parse_id(id)?),
        None => return Err(MessageError::Invalid("no `method` and no `id`")),
    };
    let outcome = match (members.remove("result"), members.remove("error")) {
        (Some(result), None) => Ok(result),
        (None, Some(error)) => Err(serde_json::from_value(error)
            .map_err(|_| MessageError::Invalid("malformed `error`"))?),
        _ => {
            return Err(MessageError::Invalid(
                "a response needs one of `result` and `error`",
            ));
        }
    };
    Ok(Message::Response { id, outcome })
}

fn id_value(id: Option<&Id>) -> Value {
    match id {
        Some(Id::Number(number)) => (*number).into(),
        Some(Id::String(text)) => text.as_str().into(),
        None => Value::Null,
    }
}

fn error_value(error: &ResponseError) -> Value {
    let mut members = Map::new();
    members.insert("code".into(), error.code.into());
    members.insert("message".into(), error.message.as_str().into());
    members.extend(error.data.clone().map(|data| ("data".into(), data)));
    Value::Object(members)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use serde_json::json;

    use super::Id;
    use super::Message;
    use super::MessageError;

    fn parse(value: &Value) -> Result<Message, MessageError> {
        Message::from_slice(value.to_string().as_bytes())
    }

    #[test]
    fn round_trips_each_kind_of_message() {
        let messages = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "a", "params": {"x": [1]}}),
            json!({"jsonrpc": "2.0", "id": "1", "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown", "params": null}),
            json!({"jsonrpc": "2.0", "method": "$/private", "params": [true]}),
            json!({"jsonrpc": "2.0", "id": 1, "result": null}),
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "bad"}}),
            json!({"jsonrpc": "2.0", "id": 3, "error": {"code": 1, "message": "m", "data": null}}),
        ];
        for value in messages {
            let bytes = parse(&value).unwrap().to_vec();
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), value);
        }
    }

    #[test]
    fn keeps_numeric_and_text_ids_apart() {
        let id_of = |id: Value| match parse(&json!({"jsonrpc": "2.0", "id": id, "method": "a"})) {
            Ok(Message::Request { id, .. }) => id,
            other => panic!("not a request: {other:?}"),
        };
        assert_eq!(id_of(json!(7)), Id::Number(7));
        assert_eq!(id_of(json!("7")), Id::String("7".into()));
    }

    #[test]
    fn rejects_text_that_is_not_json() {
        let result = Message::from_slice(b"{\"jsonrpc\"");
        assert!(matches!(result, Err(MessageError::Json(_))));
    }

    #[test]
    fn rejects_json_that_is_not_a_message() {
        let cases = [
            json!([{"jsonrpc": "2.0", "method": "a"}]),
            json!({"method": "a"}),
            json!({"jsonrpc": "1.0", "method": "a"}),
            json!({"jsonrpc": "2.0"}),
            json!({"jsonrpc": "2.0", "method": 1}),
            json!({"jsonrpc": "2.0", "id": null, "method": "a"}),
            json!({"jsonrpc": "2.0", "id": 1.5, "method": "a"}),
            json!({"jsonrpc": "2.0", "result": 1}),
            json!({"jsonrpc": "2.0", "id": 1}),
            json!({"jsonrpc": "2.0", "id": 1, "result": 1, "error": {"code": 1, "message": "m"}}),
            json!({"jsonrpc": "2.0", "id": 1, "error": "failed"}),
        ];
        for value in cases {
            let result = parse(&value);
            assert!(matches!(result, Err(MessageError::Invalid(_))), "{value}");
        }
    }
}
