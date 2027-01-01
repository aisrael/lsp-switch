//! Answers to requests from a backend when no client can answer.

use lsp_switch_lsp::error_code;
use serde_json::Value;
use serde_json::json;

use super::Outcome;
use super::response_error;

/// The answer without a client. It lets the backend continue.
pub(super) fn answer_without_client(method: &str, params: Option<&Value>) -> Outcome {
    match method {
        // `null` means that there is no value for the item.
        "workspace/configuration" => {
            let items = params
                .and_then(|params| params.get("items")?.as_array())
                .map_or(0, Vec::len);
            Ok(vec![Value::Null; items].into())
        }
        "workspace/applyEdit" => Ok(json!({
            "applied": false,
            "failureReason": "no editor is connected",
        })),
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "window/showMessageRequest" => Ok(Value::Null),
        _ if method.starts_with("workspace/") && method.ends_with("/refresh") => Ok(Value::Null),
        _ => Err(response_error(
            error_code::METHOD_NOT_FOUND,
            "no editor is connected",
        )),
    }
}
