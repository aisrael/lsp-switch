//! `lsp-switch tee`: one editor on stdio and one language server.

use lsp_switch_adapters::child::ChildServers;
use lsp_switch_adapters::child::ServerCommand;
use lsp_switch_adapters::clients::ClientStreams;
use lsp_switch_adapters::runtime;
use lsp_switch_config::Config;
use lsp_switch_config::select_language;
use lsp_switch_core::Session;
use lsp_switch_core::id::BackendId;
use lsp_switch_core::id::ClientId;
use lsp_switch_core::router::Route;
use lsp_switch_core::session::BackendConfig;
use tokio::sync::mpsc;

const BACKEND: BackendId = BackendId(0);
const EDITOR: ClientId = ClientId(0);

/// Runs until the editor leaves or the language server stops.
pub(crate) fn run(config: &Config) -> Result<(), String> {
    crate::log::start(&config.log)?;
    let directory = std::env::current_dir()
        .map_err(|error| format!("cannot get the current directory: {error}"))?;
    let language = select_language(config, &directory)?;
    let (command, backend) = backend(config, language)?;

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))?;
    let result = tokio.block_on(serve(command, backend));
    // A read from stdin can block a thread forever. Do not wait for it.
    tokio.shutdown_background();
    result
}

async fn serve(command: ServerCommand, backend: BackendConfig) -> Result<(), String> {
    let (sender, server_events) = mpsc::channel(runtime::EVENT_QUEUE_LEN);
    let mut servers = ChildServers::new(sender);
    servers
        .start(BACKEND, &command)
        .map_err(|error| format!("cannot start `{}`: {error}", command.program))?;

    let (sender, client_events) = mpsc::channel(runtime::EVENT_QUEUE_LEN);
    let mut clients = ClientStreams::new(sender);
    clients.connect(EDITOR, tokio::io::stdin(), tokio::io::stdout());

    let session = Session::new(vec![backend]);
    runtime::run(session, clients, servers, client_events, server_events).await
}

/// The only backend of a language.
fn backend(config: &Config, name: &str) -> Result<(ServerCommand, BackendConfig), String> {
    let language = config
        .languages
        .get(name)
        .ok_or_else(|| format!("language `{name}` is not defined"))?;
    let [backend_name] = &language.backends[..] else {
        return Err(format!(
            "language `{name}` has {} backends, but only one is supported",
            language.backends.len()
        ));
    };
    let undefined = || format!("backend `{backend_name}` has no command");
    let backend = config.backends.get(backend_name).ok_or_else(undefined)?;
    let (program, args) = backend.command.split_first().ok_or_else(undefined)?;
    let initialization_options = serde_json::to_value(&backend.initialization_options)
        .map_err(|error| format!("invalid options of backend `{backend_name}`: {error}"))?;
    Ok((
        ServerCommand {
            name: backend_name.clone(),
            program: program.clone(),
            args: args.to_vec(),
            env_remove: backend.env_remove.clone(),
        },
        BackendConfig {
            route: Route {
                backend: BACKEND,
                file_extensions: language.file_extensions.clone(),
            },
            initialization_options,
        },
    ))
}
