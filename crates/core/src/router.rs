//! Selects the backends for a message (ADR 005).

use serde_json::Value;

use crate::id::BackendId;

/// What the router knows about one backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The backend.
    pub backend: BackendId,
    /// The extensions of the files that it handles, without the dot. The case does not matter.
    pub file_extensions: Vec<String>,
}

/// Selects backends by the document that a message is about.
#[derive(Clone, Debug)]
pub struct Router {
    routes: Vec<Route>,
}

impl Router {
    /// Makes a router. The order of `routes` is the order of the results.
    pub fn new(routes: Vec<Route>) -> Self {
        Self { routes }
    }

    /// Returns the backends for a message from a client.
    ///
    /// A single backend gets all messages, also for files that are not in its list. For example,
    /// `rust-analyzer` gets `Cargo.toml`. With more backends, a message about a document goes to
    /// the backends for its file extension, and each other message goes to all backends. The
    /// result is empty if no backend handles the document.
    pub fn route(&self, _method: &str, params: Option<&Value>) -> Vec<BackendId> {
        let uri = params.and_then(document_uri);
        self.routes
            .iter()
            .filter(|route| {
                self.routes.len() == 1 || uri.is_none_or(|uri| handles(&route.file_extensions, uri))
            })
            .map(|route| route.backend)
            .collect()
    }
}

/// The URI of the document that the parameters are about.
///
/// It is in `textDocument`, or in the `item` of a request about a call or type hierarchy.
fn document_uri(params: &Value) -> Option<&str> {
    ["textDocument", "item"]
        .iter()
        .find_map(|member| params.get(member)?.get("uri")?.as_str())
}

fn handles(extensions: &[String], uri: &str) -> bool {
    extension(uri).is_some_and(|extension| {
        extensions
            .iter()
            .any(|handled| handled.eq_ignore_ascii_case(extension))
    })
}

/// The file extension in a URI, without the dot. A name such as `.rs` has no extension.
fn extension(uri: &str) -> Option<&str> {
    let path = uri.split(['?', '#']).next()?;
    let name = path.rsplit('/').next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(extension)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Route;
    use super::Router;
    use super::extension;
    use crate::id::BackendId;

    const RUST: BackendId = BackendId(1);
    const PYTHON: BackendId = BackendId(2);

    fn route(backend: BackendId, extensions: &[&str]) -> Route {
        Route {
            backend,
            file_extensions: extensions.iter().map(ToString::to_string).collect(),
        }
    }

    fn two_backends() -> Router {
        Router::new(vec![route(RUST, &["rs"]), route(PYTHON, &["py", "pyi"])])
    }

    #[test]
    fn a_single_backend_gets_all_messages() {
        let router = Router::new(vec![route(RUST, &["rs"])]);
        let toml = json!({"textDocument": {"uri": "file:///p/Cargo.toml"}});
        assert_eq!(router.route("textDocument/didOpen", Some(&toml)), [RUST]);
        assert_eq!(router.route("shutdown", None), [RUST]);
    }

    #[test]
    fn two_backends_get_their_own_documents() {
        let router = two_backends();
        for (uri, backends) in [
            ("file:///p/a.rs", vec![RUST]),
            ("file:///p/a.PYI", vec![PYTHON]),
            ("file:///p/a.go", vec![]),
            ("untitled:Untitled-1", vec![]),
        ] {
            let params = json!({"textDocument": {"uri": uri}, "position": {}});
            let routed = router.route("textDocument/hover", Some(&params));
            assert_eq!(routed, backends, "{uri}");
        }
    }

    #[test]
    fn a_hierarchy_item_goes_to_the_backend_of_its_document() {
        let params = json!({"item": {"name": "f", "uri": "file:///p/a.py"}});
        let routed = two_backends().route("callHierarchy/incomingCalls", Some(&params));
        assert_eq!(routed, [PYTHON]);
    }

    #[test]
    fn two_backends_get_messages_without_a_document() {
        let params = json!({"query": "x"});
        let routed = two_backends().route("workspace/symbol", Some(&params));
        assert_eq!(routed, [RUST, PYTHON]);
    }

    #[test]
    fn finds_the_extension_in_a_uri() {
        for (uri, expected) in [
            ("file:///a.b/c", None),
            ("file:///a/.rs", None),
            ("file:///a/b.tar.gz", Some("gz")),
            ("file:///a/b.rs?x=1.y#z.w", Some("rs")),
        ] {
            assert_eq!(extension(uri), expected, "{uri}");
        }
    }
}
