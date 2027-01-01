use lsp_switch_lsp::Message;
use lsp_switch_lsp::error_code;
use serde_json::Value;
use serde_json::json;

use super::BackendConfig;
use super::STOP_LIMIT;
use super::STOP_TIMER;
use super::Session;
use crate::event::Action;
use crate::event::Event;
use crate::id::BackendId;
use crate::id::ClientId;
use crate::ports::SessionPort;
use crate::router::Route;

const EDITOR: ClientId = ClientId(1);
const OTHER: ClientId = ClientId(2);
const RUST: BackendId = BackendId(1);
const PYTHON: BackendId = BackendId(2);

fn message(mut value: Value) -> Message {
    value["jsonrpc"] = "2.0".into();
    Message::from_slice(value.to_string().as_bytes()).unwrap()
}

fn config(backend: BackendId, extension: &str) -> BackendConfig {
    BackendConfig {
        route: Route {
            backend,
            file_extensions: vec![extension.to_string()],
        },
        initialization_options: json!({"from": "config"}),
    }
}

fn from_client(session: &mut Session, value: Value) -> Vec<Action> {
    session.handle(Event::FromClient(EDITOR, message(value)))
}

fn from_backend(session: &mut Session, value: Value) -> Vec<Action> {
    session.handle(Event::FromBackend(RUST, message(value)))
}

fn to_client(value: Value) -> Action {
    Action::SendToClient(EDITOR, message(value))
}

fn to_backend(value: Value) -> Action {
    Action::SendToBackend(RUST, message(value))
}

/// A session with one backend and a connected client.
fn connected() -> Session {
    let mut session = Session::new(vec![config(RUST, "rs")]);
    assert_eq!(session.handle(Event::ClientConnected(EDITOR)), []);
    session
}

/// A session after `initialize`. The next request to the backend has the ID 2.
fn ready() -> Session {
    let mut session = connected();
    from_client(
        &mut session,
        json!({"id": "i", "method": "initialize", "params": {}}),
    );
    from_backend(&mut session, json!({"id": 1, "result": {}}));
    session
}

/// The error code of the only action, a response to the client.
fn refused(actions: &[Action]) -> i64 {
    match actions {
        [
            Action::SendToClient(
                _,
                Message::Response {
                    outcome: Err(error),
                    ..
                },
            ),
        ] => error.code,
        other => panic!("not one error response: {other:?}"),
    }
}

#[test]
fn the_client_initializes_the_backend() {
    let mut session = connected();
    let params = json!({"capabilities": {"x": 1}, "initializationOptions": {"from": "editor"}});
    assert_eq!(
        from_client(
            &mut session,
            json!({"id": "i", "method": "initialize", "params": params})
        ),
        [to_backend(
            json!({"id": 1, "method": "initialize", "params": params})
        )]
    );
    let result = json!({"capabilities": {"hoverProvider": true}});
    assert_eq!(
        from_backend(&mut session, json!({"id": 1, "result": result})),
        [to_client(json!({"id": "i", "result": result}))]
    );
    let initialized = json!({"method": "initialized", "params": {}});
    assert_eq!(
        from_client(&mut session, initialized.clone()),
        [to_backend(initialized)]
    );
}

#[test]
fn configured_options_replace_absent_options() {
    for params in [json!({}), json!({"initializationOptions": null})] {
        let mut session = connected();
        let initialize = json!({"id": 9, "method": "initialize", "params": params});
        assert_eq!(
            from_client(&mut session, initialize),
            [to_backend(json!({
                "id": 1,
                "method": "initialize",
                "params": {"initializationOptions": {"from": "config"}},
            }))]
        );
    }
}

#[test]
fn a_client_can_initialize_again_after_an_error() {
    let mut session = connected();
    let initialize = json!({"id": 5, "method": "initialize", "params": {}});
    from_client(&mut session, initialize.clone());
    let error = json!({"code": 1, "message": "bad options", "data": {"retry": true}});
    assert_eq!(
        from_backend(&mut session, json!({"id": 1, "error": error})),
        [to_client(json!({"id": 5, "error": error}))]
    );
    let actions = from_client(&mut session, initialize);
    assert!(
        matches!(&actions[..], [Action::SendToBackend(..)]),
        "{actions:?}"
    );
}

#[test]
fn refuses_requests_in_the_wrong_phase() {
    let hover = json!({"id": 7, "method": "textDocument/hover", "params": {}});
    let initialize = json!({"id": 8, "method": "initialize", "params": {}});

    let mut session = connected();
    let code = refused(&from_client(&mut session, hover.clone()));
    assert_eq!(code, error_code::SERVER_NOT_INITIALIZED);
    from_client(&mut session, initialize.clone());
    let code = refused(&from_client(&mut session, hover.clone()));
    assert_eq!(code, error_code::SERVER_NOT_INITIALIZED);

    let mut session = ready();
    let code = refused(&from_client(&mut session, initialize));
    assert_eq!(code, error_code::INVALID_REQUEST);
    from_client(&mut session, json!({"id": 9, "method": "shutdown"}));
    let code = refused(&from_client(&mut session, hover));
    assert_eq!(code, error_code::INVALID_REQUEST);
}

#[test]
fn drops_notifications_before_initialize() {
    let did_open = json!({"method": "textDocument/didOpen", "params": {}});
    assert_eq!(from_client(&mut connected(), did_open), []);
}

#[test]
fn rewrites_request_ids() {
    let mut session = ready();
    let params = json!({"textDocument": {"uri": "file:///a.rs"}});
    for (client_id, backend_id) in [(json!(1), 2), (json!("1"), 3)] {
        assert_eq!(
            from_client(
                &mut session,
                json!({"id": client_id, "method": "textDocument/hover", "params": params})
            ),
            [to_backend(
                json!({"id": backend_id, "method": "textDocument/hover", "params": params})
            )]
        );
    }
    // The answers come in the other order.
    assert_eq!(
        from_backend(&mut session, json!({"id": 3, "result": "text"})),
        [to_client(json!({"id": "1", "result": "text"}))]
    );
    assert_eq!(
        from_backend(&mut session, json!({"id": 2, "result": "number"})),
        [to_client(json!({"id": 1, "result": "number"}))]
    );
    let again = from_backend(&mut session, json!({"id": 2, "result": null}));
    assert!(matches!(&again[..], [Action::Warn(_)]), "{again:?}");
}

#[test]
fn shutdown_and_exit_stop_the_backend() {
    let mut session = ready();
    assert_eq!(
        from_client(&mut session, json!({"id": 4, "method": "shutdown"})),
        [to_client(json!({"id": 4, "result": null}))]
    );
    assert_eq!(
        from_client(&mut session, json!({"method": "exit"})),
        [
            Action::Disconnect(EDITOR),
            Action::SetTimer(STOP_TIMER, STOP_LIMIT),
            to_backend(json!({"id": 2, "method": "shutdown"})),
        ]
    );
    // The connection closes after `exit`. This changes nothing.
    assert_eq!(session.handle(Event::ClientDisconnected(EDITOR)), []);
    assert_eq!(
        from_backend(&mut session, json!({"id": 2, "result": null})),
        [to_backend(json!({"method": "exit"}))]
    );
    assert_eq!(
        session.handle(Event::BackendExited(RUST)),
        [Action::CancelTimer(STOP_TIMER), Action::Finish(Ok(()))]
    );
}

#[test]
fn a_client_that_disappears_is_a_failure() {
    let mut session = ready();
    session.handle(Event::ClientDisconnected(EDITOR));
    let actions = session.handle(Event::BackendExited(RUST));
    assert!(
        matches!(&actions[..], [_, Action::Finish(Err(_))]),
        "{actions:?}"
    );
}

#[test]
fn a_backend_without_initialize_gets_only_exit() {
    let actions = connected().handle(Event::ClientDisconnected(EDITOR));
    assert_eq!(actions[1..], [to_backend(json!({"method": "exit"}))]);
}

#[test]
fn kills_a_backend_that_does_not_stop() {
    let mut session = ready();
    session.handle(Event::ClientDisconnected(EDITOR));
    assert_eq!(
        session.handle(Event::TimerFired(STOP_TIMER)),
        [Action::KillBackend(RUST)]
    );
}

#[test]
fn a_crash_ends_open_requests_and_the_session() {
    let mut session = ready();
    from_client(&mut session, json!({"id": 6, "method": "slow"}));
    let actions = session.handle(Event::BackendExited(RUST));
    assert_eq!(refused(&actions[..1]), error_code::INTERNAL_ERROR);
    assert_eq!(actions[1], Action::Disconnect(EDITOR));
    assert!(
        matches!(actions.last(), Some(Action::Finish(Err(_)))),
        "{actions:?}"
    );
}

#[test]
fn a_crash_during_initialize_is_an_error_response() {
    let mut session = connected();
    from_client(
        &mut session,
        json!({"id": 1, "method": "initialize", "params": {}}),
    );
    let actions = session.handle(Event::BackendExited(RUST));
    assert_eq!(refused(&actions[..1]), error_code::INTERNAL_ERROR);
}

#[test]
fn refuses_a_second_client() {
    let mut session = ready();
    session.handle(Event::ClientConnected(OTHER));
    let initialize = message(json!({"id": 1, "method": "initialize", "params": {}}));
    let code = refused(&session.handle(Event::FromClient(OTHER, initialize)));
    assert_eq!(code, error_code::REQUEST_FAILED);
    // The first client continues to work.
    assert_eq!(session.handle(Event::ClientDisconnected(OTHER)), []);
}

#[test]
fn two_backends_share_one_client() {
    let mut session = Session::new(vec![config(RUST, "rs"), config(PYTHON, "py")]);
    session.handle(Event::ClientConnected(EDITOR));
    let initialize = json!({"id": 1, "method": "initialize", "params": {}});
    assert_eq!(from_client(&mut session, initialize).len(), 2);

    // The client gets its answer after the last backend.
    let first = session.handle(Event::FromBackend(
        PYTHON,
        message(json!({"id": 2, "result": {"from": "python"}})),
    ));
    assert_eq!(first, []);
    assert_eq!(
        from_backend(&mut session, json!({"id": 1, "result": {"from": "rust"}})),
        [to_client(json!({"id": 1, "result": {"from": "rust"}}))]
    );

    let hover = |uri| {
        json!({
            "id": 2,
            "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}},
        })
    };
    let actions = from_client(&mut session, hover("file:///a.py"));
    assert!(matches!(
        &actions[..],
        [Action::SendToBackend(PYTHON, Message::Request { .. })]
    ));
    let code = refused(&from_client(&mut session, hover("file:///a.go")));
    assert_eq!(code, error_code::REQUEST_FAILED);

    // The session finishes after the last backend.
    session.handle(Event::ClientDisconnected(EDITOR));
    assert_eq!(session.handle(Event::BackendExited(RUST)), []);
    assert_eq!(session.handle(Event::BackendExited(PYTHON)).len(), 2);
}

/// Each row of section 5.3 of the plan: a request from the server, and the answer without a client.
fn server_requests() -> Vec<(&'static str, Value, Value)> {
    let null = json!({"result": null});
    vec![
        (
            "workspace/configuration",
            json!({"items": [{"section": "a"}, {"section": "b"}]}),
            json!({"result": [null, null]}),
        ),
        (
            "client/registerCapability",
            json!({"registrations": []}),
            null.clone(),
        ),
        (
            "client/unregisterCapability",
            json!({"unregisterations": []}),
            null.clone(),
        ),
        (
            "window/workDoneProgress/create",
            json!({"token": "t"}),
            null.clone(),
        ),
        (
            "workspace/semanticTokens/refresh",
            Value::Null,
            null.clone(),
        ),
        (
            "workspace/applyEdit",
            json!({"edit": {}}),
            json!({"result": {"applied": false, "failureReason": "no editor is connected"}}),
        ),
        (
            "window/showMessageRequest",
            json!({"type": 1, "message": "m"}),
            null,
        ),
        (
            "experimental/other",
            json!({}),
            json!({"error": {"code": -32601, "message": "no editor is connected"}}),
        ),
    ]
}

#[test]
fn the_client_answers_requests_from_the_server() {
    for (method, params, _) in server_requests() {
        let mut session = ready();
        let request =
            |id: Value| json!({"id": id, "method": method, "params": params, "jsonrpc": "2.0"});
        assert_eq!(
            from_backend(&mut session, request(json!("s1"))),
            [to_client(request(json!(2)))],
            "{method}"
        );
        for outcome in [
            json!({"result": [1]}),
            json!({"error": {"code": 4, "message": "no"}}),
        ] {
            let mut session = ready();
            from_backend(&mut session, request(json!("s1")));
            let (mut reply, mut expected) = (outcome.clone(), outcome);
            reply["id"] = 2.into();
            expected["id"] = "s1".into();
            assert_eq!(from_client(&mut session, reply), [to_backend(expected)]);
        }
    }
}

#[test]
fn the_session_answers_when_the_client_shut_down() {
    for (method, params, mut answer) in server_requests() {
        let mut session = ready();
        from_client(&mut session, json!({"id": 1, "method": "shutdown"}));
        let request = json!({"id": 5, "method": method, "params": params});
        answer["id"] = 5.into();
        let actions = from_backend(&mut session, request);
        assert_eq!(actions, [to_backend(answer)], "{method}");
    }
}

#[test]
fn the_session_answers_open_requests_when_the_client_leaves() {
    for (method, params, mut answer) in server_requests() {
        let mut session = ready();
        from_backend(
            &mut session,
            json!({"id": 5, "method": method, "params": params}),
        );
        answer["id"] = 5.into();
        let actions = session.handle(Event::ClientDisconnected(EDITOR));
        assert_eq!(actions[0], to_backend(answer), "{method}");
    }
}

#[test]
fn notifications_from_the_server_go_to_the_client() {
    let log = json!({"method": "window/logMessage", "params": {"type": 3, "message": "m"}});
    // A server can log before it answers `initialize`.
    let mut session = connected();
    from_client(
        &mut session,
        json!({"id": 1, "method": "initialize", "params": {}}),
    );
    assert_eq!(
        from_backend(&mut session, log.clone()),
        [to_client(log.clone())]
    );

    let mut session = ready();
    let private = json!({"method": "experimental/serverStatus", "params": {"health": "ok"}});
    assert_eq!(
        from_backend(&mut session, private.clone()),
        [to_client(private)]
    );
    from_client(&mut session, json!({"id": 2, "method": "shutdown"}));
    assert_eq!(from_backend(&mut session, log), []);
}

#[test]
fn a_response_to_an_unknown_request_is_dropped() {
    let actions = from_client(&mut ready(), json!({"id": 77, "result": null}));
    assert!(matches!(&actions[..], [Action::Warn(_)]), "{actions:?}");
}

#[test]
fn cancels_the_request_of_the_client() {
    let mut session = ready();
    for id in [json!(1), json!("1")] {
        from_client(&mut session, json!({"id": id, "method": "slow"}));
    }
    let cancel = |id: Value| json!({"method": "$/cancelRequest", "params": {"id": id}});
    assert_eq!(
        from_client(&mut session, cancel(json!("1"))),
        [to_backend(cancel(json!(3)))]
    );
    // The backend still answers. After that, the ID is unknown.
    let error = json!({"code": -32800, "message": "cancelled"});
    assert_eq!(
        from_backend(&mut session, json!({"id": 3, "error": error})),
        [to_client(json!({"id": "1", "error": error}))]
    );
    assert_eq!(from_client(&mut session, cancel(json!("1"))), []);
}

#[test]
fn cancels_the_request_of_the_server() {
    let mut session = ready();
    from_backend(&mut session, json!({"id": "s", "method": "ask"}));
    let cancel = |id: Value| json!({"method": "$/cancelRequest", "params": {"id": id}});
    assert_eq!(
        from_backend(&mut session, cancel(json!("s"))),
        [to_client(cancel(json!(2)))]
    );
}

#[test]
fn rewrites_progress_tokens() {
    let mut session = ready();
    let request = |id, work: &str, partial: Value| {
        json!({"id": id, "method": "workspace/symbol", "params": {
            "query": "q", "workDoneToken": work, "partialResultToken": partial,
        }})
    };
    assert_eq!(
        from_client(&mut session, request(7, "mine", json!(5))),
        [to_backend(request(
            2,
            "lsp-switch/2/0",
            json!("lsp-switch/2/1")
        ))]
    );
    let progress =
        |token: Value| json!({"method": "$/progress", "params": {"token": token, "value": [1]}});
    for (sent, received) in [
        ("lsp-switch/2/0", json!("mine")),
        ("lsp-switch/2/1", json!(5)),
    ] {
        assert_eq!(
            from_backend(&mut session, progress(json!(sent))),
            [to_client(progress(received))]
        );
    }

    let cancel = |token: &str| json!({"method": "window/workDoneProgress/cancel", "params": {"token": token}});
    assert_eq!(
        from_client(&mut session, cancel("mine")),
        [to_backend(cancel("lsp-switch/2/0"))]
    );

    from_backend(&mut session, json!({"id": 2, "result": null}));
    let late = progress(json!("lsp-switch/2/0"));
    assert_eq!(from_backend(&mut session, late), []);
}

#[test]
fn keeps_the_progress_tokens_of_the_server() {
    let mut session = ready();
    let progress = json!({"method": "$/progress", "params": {"token": "indexing", "value": {}}});
    assert_eq!(
        from_backend(&mut session, progress.clone()),
        [to_client(progress)]
    );
    let cancel =
        json!({"method": "window/workDoneProgress/cancel", "params": {"token": "indexing"}});
    assert_eq!(
        from_client(&mut session, cancel.clone()),
        [to_backend(cancel)]
    );
}

#[test]
fn rewrites_the_progress_token_of_initialize() {
    let mut session = connected();
    let params = json!({"workDoneToken": 1});
    from_client(
        &mut session,
        json!({"id": 1, "method": "initialize", "params": params}),
    );
    let progress = |token| json!({"method": "$/progress", "params": {"token": token, "value": 0}});
    assert_eq!(
        from_backend(&mut session, progress(json!("lsp-switch/1/0"))),
        [to_client(progress(json!(1)))]
    );
}
