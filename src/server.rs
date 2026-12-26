//! HTTP surface: the bundled single-page UI, its static assets, and the JSON
//! API it polls.

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use serde::{Deserialize, Serialize};
use zerostack_client_sdk::sessions::{MessageRole, SessionStore};

use crate::artifacts::{self, safe_join, valid_name};
use crate::providers;
use crate::{Access, App, Project, export, files, latex, mcp, now_secs, turn, turns, watch};

/// Everything `bun run build` wrote to `web/dist`, embedded at compile time.
mod embedded {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

/// Refuse to pull a file this large into memory to serve it.
const MAX_SERVED_BYTES: u64 = 256 << 20;

/// Artifact outputs and the UI shell change under a stable URL, so the browser
/// must revalidate them: a regenerated figure has to show up on the next poll.
const NO_STORE: &str = "no-store";

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/projects", post(add_project))
        .route("/projects/{id}", delete(remove_project))
        .route("/projects/{id}/select", post(select_project))
        .route("/state", get(state))
        .route("/transcript", get(transcript))
        .route("/prompt", post(prompt))
        .route("/access", post(set_access))
        .route("/new", post(new_session))
        .route("/sessions/{id}/select", post(select_session))
        .route("/providers", get(list_providers))
        .route("/providers/active", post(set_provider))
        .route("/providers/{name}/key", post(set_key).delete(clear_key))
        .route("/mcp", get(list_mcp))
        .route("/mcp/{name}", post(set_mcp))
        .route("/files", get(file_tree))
        .route("/files/{*path}", get(file_read).put(file_write))
        .route("/artifacts", get(list_artifacts))
        .route("/artifacts/{name}/source", get(artifact_source))
        .route("/artifacts/{name}/file/{*path}", get(artifact_file))
        .route("/artifacts/{name}/regenerate", post(regenerate))
        .route("/turns", get(list_turns))
        .route("/export/bundle", get(export_bundle))
        .route("/export/report", get(export_report))
        .route("/latex", get(latex_engine))
        .route("/artifacts/{name}/sources", get(latex_sources))
        .route(
            "/artifacts/{name}/source/{*path}",
            get(latex_read).put(latex_write).delete(latex_remove),
        )
        .route(
            "/artifacts/{name}/compile",
            get(compile_status).post(compile_start),
        )
        .layer(middleware::from_fn_with_state(app.clone(), auth));

    Router::new()
        .route("/", get(index))
        .route("/{*path}", get(asset))
        .nest("/api", api)
        .with_state(app)
}

async fn index() -> Response {
    serve_asset("index.html")
}

async fn asset(UrlPath(path): UrlPath<String>) -> Response {
    serve_asset(&path)
}

/// Serve one file out of the bundle. Hashed build output is immutable; the
/// shell is not, so a rebuilt UI is picked up on the next reload.
fn serve_asset(path: &str) -> Response {
    let Some((file, body)) = lookup(path.trim_start_matches('/')) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let cache = if file.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        NO_STORE
    };
    (
        [(CONTENT_TYPE, asset_type(file)), (CACHE_CONTROL, cache)],
        body,
    )
        .into_response()
}

fn lookup(path: &str) -> Option<(&'static str, &'static [u8])> {
    let path = if path.is_empty() { "index.html" } else { path };
    embedded::FILES
        .iter()
        .copied()
        .find(|(name, _)| *name == path)
}

fn asset_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Reaching this UI means reaching a shell on the host, so a configured token
/// gates every API call.
async fn auth(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    if token_ok(&app, &request) {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, "missing or wrong token").into_response()
    }
}

fn token_ok(app: &App, request: &Request) -> bool {
    let Some(expected) = app.token.as_deref() else {
        return true;
    };
    let from_header = request
        .headers()
        .get("x-token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == expected);
    let from_query = request.uri().query().is_some_and(|query| {
        query.split('&').any(|pair| {
            let mut parts = pair.splitn(2, '=');
            parts.next() == Some("token") && parts.next() == Some(expected)
        })
    });
    from_header || from_query
}

#[derive(Serialize)]
struct ProjectView {
    id: String,
    root: String,
    artifacts: String,
    running: bool,
}

fn project_view(project: &Arc<Project>) -> ProjectView {
    ProjectView {
        id: project.id.clone(),
        root: project.root.display().to_string(),
        artifacts: project.artifacts.display().to_string(),
        running: project.inner.lock().unwrap().running,
    }
}

/// One conversation in the sidebar.
#[derive(Serialize)]
struct SessionView {
    id: String,
    title: String,
    updated: u64,
    active: bool,
}

#[derive(Serialize)]
struct StateView {
    /// Id of the project every other route operates on, plus the whole list so
    /// the switcher knows what else is on offer.
    current: String,
    projects: Vec<ProjectView>,
    /// `$HOME`, so the UI can show `~/data/run7` without guessing.
    home: Option<String>,
    session: Option<String>,
    /// Every conversation this project has had, newest first.
    sessions: Vec<SessionView>,
    access: Access,
    running: bool,
    turn: u64,
    stream: String,
    stderr: String,
    error: Option<String>,
    /// Bumped when a watched source file changes under the editor, whether the
    /// agent or the scientist wrote it.
    edits: watch::Rev,
}

async fn state(State(app): State<Arc<App>>) -> Json<StateView> {
    let project = app.current();
    // Read every project's flag before taking the current one's lock:
    // `project_view` locks it too.
    let projects: Vec<ProjectView> = app.projects().iter().map(project_view).collect();
    let inner = project.inner.lock().unwrap();
    let sessions = inner
        .sessions
        .iter()
        .map(|session| SessionView {
            id: session.id.clone(),
            title: session.title.clone(),
            updated: session.updated,
            active: inner.session.as_deref() == Some(session.id.as_str()),
        })
        .collect();
    Json(StateView {
        current: project.id.clone(),
        projects,
        home: home().map(|path| path.display().to_string()),
        session: inner.session.clone(),
        sessions,
        access: inner.access,
        running: inner.running,
        turn: inner.turn,
        stream: inner.stream.clone(),
        stderr: inner.stderr.clone(),
        error: inner.error.clone(),
        edits: app.watch.rev(&project.id),
    })
}

#[derive(Deserialize)]
struct AddProjectRequest {
    path: String,
}

async fn add_project(
    State(app): State<Arc<App>>,
    Json(request): Json<AddProjectRequest>,
) -> Response {
    let text = request.path.trim();
    if text.is_empty() {
        return (StatusCode::BAD_REQUEST, "a directory is required").into_response();
    }
    match app.add(&expand_home(text, home().as_deref()), None) {
        Ok(project) => Json(project_view(&project)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, format!("{error:#}")).into_response(),
    }
}

async fn select_project(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> Response {
    if app.select(&id) {
        Json(project_view(&app.current())).into_response()
    } else {
        (StatusCode::NOT_FOUND, "no such project").into_response()
    }
}

async fn remove_project(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> Response {
    match app.remove(&id) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (StatusCode::CONFLICT, format!("{error:#}")).into_response(),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Let the scientist type `~/data/run7` instead of an absolute path.
fn expand_home(path: &str, home: Option<&FsPath>) -> PathBuf {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

#[derive(Serialize)]
struct Entry {
    role: &'static str,
    text: String,
    tool: Option<String>,
}

#[derive(Serialize)]
struct TranscriptView {
    entries: Vec<Entry>,
    session: Option<String>,
    model: String,
    cost: f64,
    input_tokens: u64,
    output_tokens: u64,
    error: Option<String>,
}

/// The authoritative transcript, read from the zerostack session file the
/// daemon is driving.
async fn transcript(State(app): State<Arc<App>>) -> Json<TranscriptView> {
    let project = app.current();
    let (session, error) = {
        let inner = project.inner.lock().unwrap();
        (inner.session.clone(), inner.error.clone())
    };
    let mut view = TranscriptView {
        entries: Vec::new(),
        session: session.clone(),
        model: String::new(),
        cost: 0.0,
        input_tokens: 0,
        output_tokens: 0,
        error,
    };
    let Some(id) = session else {
        return Json(view);
    };
    let Ok(record) = SessionStore::discover().load(&id) else {
        return Json(view);
    };

    view.model = record.model.clone();
    view.cost = record.total_cost;
    view.input_tokens = record.total_input_tokens;
    view.output_tokens = record.total_output_tokens;
    for message in &record.messages {
        let role = match message.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
            MessageRole::ToolCall | MessageRole::SubagentToolCall => "tool_call",
            MessageRole::ToolResult => "tool_result",
            _ => "system",
        };
        view.entries.push(Entry {
            role,
            text: message.content.clone(),
            tool: message
                .tool
                .as_ref()
                .and_then(|tool| tool.name().map(str::to_string)),
        });
    }
    Json(view)
}

#[derive(Deserialize)]
struct PromptRequest {
    prompt: String,
}

async fn prompt(State(app): State<Arc<App>>, Json(request): Json<PromptRequest>) -> Response {
    let text = request.prompt.trim().to_string();
    if text.is_empty() {
        return (StatusCode::BAD_REQUEST, "empty prompt").into_response();
    }
    let project = app.current();
    {
        // One agent per project: the project directory is the shared state two
        // agents would fight over.
        let mut inner = project.inner.lock().unwrap();
        if inner.running {
            return (
                StatusCode::CONFLICT,
                "an agent is already running in this project",
            )
                .into_response();
        }
        inner.running = true;
        inner.stream.clear();
        inner.stderr.clear();
        inner.error = None;
    }
    let owned = project.clone();
    let settings = app.providers.clone();
    let mcp = app.mcp.clone();
    tokio::spawn(async move { turn::run(owned, text, settings, mcp).await });
    StatusCode::ACCEPTED.into_response()
}

#[derive(Deserialize)]
struct AccessRequest {
    access: Access,
}

async fn set_access(
    State(app): State<Arc<App>>,
    Json(request): Json<AccessRequest>,
) -> Json<Access> {
    let project = app.current();
    project.inner.lock().unwrap().access = request.access;
    project.save();
    Json(request.access)
}

/// Switch the project to a conversation it already had. The transcript route
/// reads whichever session is active, so the UI reloads from there.
async fn select_session(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> Response {
    let project = app.current();
    let mut inner = project.inner.lock().unwrap();
    if inner.running {
        return (
            StatusCode::CONFLICT,
            "an agent is still running; wait for it to finish",
        )
            .into_response();
    }
    if !inner.sessions.iter().any(|session| session.id == id) {
        return (StatusCode::NOT_FOUND, "no such session").into_response();
    }
    inner.session = Some(id);
    inner.stream.clear();
    inner.stderr.clear();
    inner.error = None;
    inner.turn += 1;
    drop(inner);
    project.save();
    StatusCode::NO_CONTENT.into_response()
}

async fn new_session(State(app): State<Arc<App>>) -> Response {
    let project = app.current();
    {
        let mut inner = project.inner.lock().unwrap();
        if inner.running {
            return (
                StatusCode::CONFLICT,
                "an agent is still running; wait for it to finish",
            )
                .into_response();
        }
        inner.session = None;
        inner.stream.clear();
        inner.stderr.clear();
        inner.error = None;
        inner.turn += 1;
    }
    project.save();
    StatusCode::OK.into_response()
}

/// The current project's tree, for the floating explorer.
async fn file_tree(State(app): State<Arc<App>>) -> Json<Vec<files::Entry>> {
    Json(files::tree(&app.current().root))
}

async fn file_read(State(app): State<Arc<App>>, UrlPath(path): UrlPath<String>) -> Response {
    match files::read(&app.current().root, &path) {
        Ok(file) => no_store_json(file),
        Err(error) => (StatusCode::NOT_FOUND, format!("{error:#}")).into_response(),
    }
}

/// Save a buffer from the explorer. Like the LaTeX editor, `If-Match` carries
/// the hash the buffer was based on, so a stale copy cannot win.
async fn file_write(
    State(app): State<Arc<App>>,
    UrlPath(path): UrlPath<String>,
    headers: HeaderMap,
    Json(request): Json<WriteRequest>,
) -> Response {
    let if_match = headers
        .get("if-match")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    match files::write(
        &app.current().root,
        &path,
        &request.text,
        if_match.as_deref(),
    ) {
        Ok(files::Written::Saved(file)) => no_store_json(file),
        Ok(files::Written::Conflict(disk)) => (
            StatusCode::CONFLICT,
            format!("{} changed on disk (now {})", disk.path, disk.hash),
        )
            .into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, format!("{error:#}")).into_response(),
    }
}

/// One row of the shelf, plus the newest run that touched it.
#[derive(Serialize)]
struct ArtifactView {
    #[serde(flatten)]
    artifact: artifacts::Artifact,
    last_turn: Option<u64>,
}

async fn list_artifacts(State(app): State<Arc<App>>) -> Json<Vec<ArtifactView>> {
    let project = app.current();
    let turns = project.inner.lock().unwrap().turns.clone();
    let views = artifacts::list(&project.artifacts)
        .into_iter()
        .map(|artifact| {
            let last_turn = turns
                .iter()
                .find(|turn| turn.artifacts.iter().any(|name| name == &artifact.name))
                .map(|turn| turn.n);
            ArtifactView {
                artifact,
                last_turn,
            }
        })
        .collect();
    Json(views)
}

/// Every run the project has had, newest first.
async fn list_turns(State(app): State<Arc<App>>) -> Json<Vec<turns::Turn>> {
    Json(app.current().inner.lock().unwrap().turns.clone())
}

async fn artifact_source(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let script = app.current().artifacts.join(&name).join("run.py");
    match tokio::fs::read_to_string(&script).await {
        Ok(source) => (
            [
                (CONTENT_TYPE, "text/plain; charset=utf-8"),
                (CACHE_CONTROL, NO_STORE),
            ],
            source,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no run.py in this artifact").into_response(),
    }
}

async fn artifact_file(
    State(app): State<Arc<App>>,
    UrlPath((name, path)): UrlPath<(String, String)>,
) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let root = app.current().artifacts.join(&name).join("outputs");
    let Some(target) = safe_join(&root, &path) else {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    };
    let size = match tokio::fs::metadata(&target).await {
        Ok(meta) if meta.is_file() => meta.len(),
        _ => return (StatusCode::NOT_FOUND, "no such output").into_response(),
    };
    if size > MAX_SERVED_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            "output is too large to serve",
        )
            .into_response();
    }
    match tokio::fs::read(&target).await {
        Ok(bytes) => (
            [
                (CONTENT_TYPE, artifacts::content_type(&target)),
                (CACHE_CONTROL, NO_STORE),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no such output").into_response(),
    }
}

/// Re-run an artifact, and write down what the re-run changed so the figure
/// keeps answering where it came from.
async fn regenerate(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let project = app.current();
    let before = artifacts::snapshot(&project.artifacts);
    let started = now_secs();
    let (session, access) = {
        let inner = project.inner.lock().unwrap();
        (inner.session.clone(), inner.access)
    };
    let outcome = artifacts::regenerate(project.clone(), name.clone()).await;
    let after = artifacts::snapshot(&project.artifacts);
    let run = |ok: bool, code: Option<i32>, error: Option<String>| turns::Turn {
        n: 0,
        kind: turns::Kind::Regenerate,
        prompt: format!("regenerate {name}"),
        session: session.clone(),
        access,
        started,
        finished: now_secs(),
        ok,
        code,
        error,
        artifacts: artifacts::changed(&before, &after),
    };
    match outcome {
        Ok(output) => {
            project.record(run(output.ok, output.code, None));
            Json(output).into_response()
        }
        Err(error) => {
            let message = format!("{error:#}");
            project.record(run(false, None, Some(message.clone())));
            (StatusCode::INTERNAL_SERVER_ERROR, message).into_response()
        }
    }
}

/// The shelf and its provenance as one zip archive.
async fn export_bundle(State(app): State<Arc<App>>) -> Response {
    let project = app.current();
    match export::bundle(&project) {
        Ok(bytes) => (
            [
                (CONTENT_TYPE, "application/zip".to_string()),
                (
                    CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{}\"", export_name(&project, "zip")),
                ),
                (CACHE_CONTROL, NO_STORE.to_string()),
            ],
            bytes,
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("building the bundle: {error:#}"),
        )
            .into_response(),
    }
}

/// A standalone HTML report of the project's artifacts.
async fn export_report(State(app): State<Arc<App>>) -> Response {
    let project = app.current();
    match export::report(&project) {
        Ok(html) => (
            [
                (CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                (CACHE_CONTROL, NO_STORE.to_string()),
            ],
            html,
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("building the report: {error:#}"),
        )
            .into_response(),
    }
}

/// A download filename from the project directory, with nothing that needs
/// quoting in a header.
fn export_name(project: &Project, extension: &str) -> String {
    let stem = project
        .root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into());
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{stem}-artifacts.{extension}")
}

/// The LaTeX engine the editor will shell out to, or `null` when this machine
/// has none: the editor still edits, it just cannot compile.
async fn latex_engine() -> Json<Option<latex::EngineView>> {
    Json(latex::engine())
}

async fn latex_sources(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let dir = app.current().artifacts.join(&name);
    if !dir.is_dir() {
        return (StatusCode::NOT_FOUND, "no such artifact").into_response();
    }
    Json(latex::sources(&dir)).into_response()
}

async fn latex_read(
    State(app): State<Arc<App>>,
    UrlPath((name, path)): UrlPath<(String, String)>,
) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let dir = app.current().artifacts.join(&name);
    match latex::read(&dir, &path) {
        Ok(file) => no_store_json(file),
        Err(error) => (StatusCode::NOT_FOUND, format!("{error:#}")).into_response(),
    }
}

#[derive(Deserialize)]
struct WriteRequest {
    text: String,
}

/// Save a buffer. `If-Match` carries the hash the buffer was based on, so a
/// stale copy cannot overwrite what the agent wrote in the meantime.
async fn latex_write(
    State(app): State<Arc<App>>,
    UrlPath((name, path)): UrlPath<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<WriteRequest>,
) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let if_match = headers
        .get("if-match")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let dir = app.current().artifacts.join(&name);
    match latex::write(&dir, &path, &request.text, if_match.as_deref()) {
        Ok(latex::Written::Saved(file)) => no_store_json(file),
        Ok(latex::Written::Conflict(disk)) => (
            StatusCode::CONFLICT,
            format!("{} changed on disk (now {})", disk.path, disk.hash),
        )
            .into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, format!("{error:#}")).into_response(),
    }
}

async fn latex_remove(
    State(app): State<Arc<App>>,
    UrlPath((name, path)): UrlPath<(String, String)>,
) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let dir = app.current().artifacts.join(&name);
    match latex::remove(&dir, &path) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, format!("{error:#}")).into_response(),
    }
}

/// Start (or supersede) a compile; the editor polls the same route for its
/// result rather than holding a request open.
async fn compile_start(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    match latex::start(app, &name) {
        Ok(job) => (StatusCode::ACCEPTED, Json(job)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, format!("{error:#}")).into_response(),
    }
}

async fn compile_status(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !valid_name(&name) {
        return (StatusCode::BAD_REQUEST, "bad artifact name").into_response();
    }
    let key = format!("{}/{name}", app.current().id);
    Json(app.latex.view(&key)).into_response()
}

fn no_store_json<T: Serialize>(value: T) -> Response {
    ([(CACHE_CONTROL, NO_STORE)], Json(value)).into_response()
}

/// One provider in the settings dialog.
#[derive(Serialize)]
struct ProviderView {
    name: String,
    /// True for an entry the scientist defined in zerostack's `config.toml`.
    custom: bool,
    env_var: Option<String>,
    base_url: Option<String>,
    needs_key: bool,
    /// A key is stored in the daemon, or the env var it reads is already set.
    has_key: bool,
    /// The key came from this UI rather than the environment.
    stored_key: bool,
}

#[derive(Serialize)]
struct ProvidersView {
    /// What a turn will ask: the daemon's choice, else zerostack's own config.
    active: String,
    model: String,
    /// True while the daemon overrides zerostack's config file.
    overridden: bool,
    config_file: Option<String>,
    providers: Vec<ProviderView>,
}

/// Everything the settings dialog shows, keys reduced to "set or not".
fn providers_view(app: &App) -> ProvidersView {
    let config = providers::read_config();
    let settings = app.providers.lock().unwrap().clone();
    let list = providers::providers(&config)
        .into_iter()
        .map(|provider| {
            let env_set = provider
                .env_var
                .as_deref()
                .is_some_and(|var| std::env::var_os(var).is_some_and(|value| !value.is_empty()));
            let stored = settings
                .keys
                .get(&provider.name)
                .is_some_and(|key| !key.is_empty());
            ProviderView {
                name: provider.name,
                custom: provider.custom,
                env_var: provider.env_var,
                base_url: provider.base_url,
                needs_key: provider.needs_key,
                has_key: env_set || stored,
                stored_key: stored,
            }
        })
        .collect();
    let overridden = settings.provider.is_some() || settings.model.is_some();
    ProvidersView {
        active: settings
            .provider
            .clone()
            .or_else(|| config.provider.clone())
            .unwrap_or_default(),
        model: settings
            .model
            .clone()
            .or_else(|| config.model.clone())
            .unwrap_or_default(),
        overridden,
        config_file: providers::config_path().map(|path| path.display().to_string()),
        providers: list,
    }
}

async fn list_providers(State(app): State<Arc<App>>) -> Json<ProvidersView> {
    Json(providers_view(&app))
}

#[derive(Deserialize)]
struct ActiveProviderRequest {
    /// Empty hands the choice back to zerostack's config.
    provider: String,
    model: String,
}

async fn set_provider(
    State(app): State<Arc<App>>,
    Json(request): Json<ActiveProviderRequest>,
) -> Response {
    let provider = request.provider.trim().to_string();
    if !provider.is_empty()
        && !providers::providers(&providers::read_config())
            .iter()
            .any(|candidate| candidate.name == provider)
    {
        return (
            StatusCode::BAD_REQUEST,
            format!("unknown provider {provider:?}"),
        )
            .into_response();
    }
    {
        let mut settings = app.providers.lock().unwrap();
        settings.provider = (!provider.is_empty()).then_some(provider);
        let model = request.model.trim().to_string();
        settings.model = (!model.is_empty()).then_some(model);
    }
    saved(app)
}

#[derive(Deserialize)]
struct KeyRequest {
    key: String,
}

async fn set_key(
    State(app): State<Arc<App>>,
    UrlPath(name): UrlPath<String>,
    Json(request): Json<KeyRequest>,
) -> Response {
    if !known_provider(&name) {
        return (
            StatusCode::BAD_REQUEST,
            format!("unknown provider {name:?}"),
        )
            .into_response();
    }
    let key = request.key.trim().to_string();
    {
        let mut settings = app.providers.lock().unwrap();
        if key.is_empty() {
            settings.keys.remove(&name);
        } else {
            settings.keys.insert(name, key);
        }
    }
    saved(app)
}

async fn clear_key(State(app): State<Arc<App>>, UrlPath(name): UrlPath<String>) -> Response {
    if !known_provider(&name) {
        return (
            StatusCode::BAD_REQUEST,
            format!("unknown provider {name:?}"),
        )
            .into_response();
    }
    app.providers.lock().unwrap().keys.remove(&name);
    saved(app)
}

fn known_provider(name: &str) -> bool {
    providers::providers(&providers::read_config())
        .iter()
        .any(|provider| provider.name == name)
}

/// One MCP server as the dialog shows it: what it is, and how it is set up.
#[derive(Serialize)]
struct McpServerView {
    name: String,
    title: String,
    /// One phrase, for the row.
    summary: String,
    /// How to get an account, a login or a local service working, when the row
    /// alone is not enough; the help popup lists these.
    setup: Option<String>,
    docs: String,
    /// `stdio` for a command zerostack runs, `http` for a URL.
    kind: &'static str,
    /// What to run once to get the server, when it is not just a URL.
    install: Option<String>,
    /// True while the server is handed to every turn.
    enabled: bool,
    /// The command line or URL a turn will use, defaults filled in.
    target: String,
    /// The catalog's own command line or URL, to reset a field to.
    default_target: String,
    /// True when the program a stdio command line starts is on PATH.
    installed: bool,
    /// True for a hosted server that needs `/mcp login` in zerostack.
    oauth: bool,
    logged_in: bool,
    vars: Vec<McpVarView>,
}

/// One environment variable of an MCP server. A secret's value is never sent
/// back, only whether one is set.
#[derive(Serialize)]
struct McpVarView {
    key: String,
    hint: String,
    secret: bool,
    value: String,
    set: bool,
}

#[derive(Serialize)]
struct McpView {
    servers: Vec<McpServerView>,
    /// The file OAuth blocks are written to, when there is a TOML one.
    config_file: Option<String>,
}

fn mcp_view(app: &App) -> McpView {
    let settings = app.mcp.lock().unwrap().clone();
    let servers = mcp::CATALOG
        .iter()
        .map(|server| {
            let entry = settings.entry(server.name);
            let target = server.target(&entry);
            let vars = server
                .vars
                .iter()
                .map(|var| {
                    let value = server
                        .env(&entry)
                        .into_iter()
                        .find(|(key, _)| key == var.key)
                        .map(|(_, value)| value)
                        .unwrap_or_default();
                    McpVarView {
                        key: var.key.to_string(),
                        hint: var.hint.to_string(),
                        secret: var.secret,
                        value: if var.secret { String::new() } else { value.clone() },
                        set: !value.is_empty(),
                    }
                })
                .collect();
            McpServerView {
                name: server.name.to_string(),
                title: server.title.to_string(),
                summary: server.summary.to_string(),
                setup: server.setup.map(str::to_string),
                docs: server.docs.to_string(),
                kind: if server.kind == mcp::Kind::Stdio { "stdio" } else { "http" },
                install: server.install.map(str::to_string),
                enabled: entry.enabled,
                installed: mcp::installed(&target),
                target,
                default_target: server.default.to_string(),
                oauth: server.oauth,
                logged_in: mcp::logged_in(server.name),
                vars,
            }
        })
        .collect();
    McpView {
        servers,
        config_file: providers::config_path().map(|path| path.display().to_string()),
    }
}

async fn list_mcp(State(app): State<Arc<App>>) -> Json<McpView> {
    Json(mcp_view(&app))
}

#[derive(Deserialize)]
struct McpRequest {
    enabled: bool,
    /// Left out when only the toggle changed.
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    url: Option<String>,
    /// Variable name to value; `null` clears a stored value. A name left out
    /// keeps what is stored, so a secret never has to travel back to the UI.
    #[serde(default)]
    env: std::collections::BTreeMap<String, Option<String>>,
}

async fn set_mcp(
    State(app): State<Arc<App>>,
    UrlPath(name): UrlPath<String>,
    Json(request): Json<McpRequest>,
) -> Response {
    let Some(server) = mcp::server(&name) else {
        return (StatusCode::BAD_REQUEST, format!("unknown MCP server {name:?}")).into_response();
    };
    if let Some(key) = request
        .env
        .keys()
        .find(|key| !server.vars.iter().any(|var| var.key == *key))
    {
        return (
            StatusCode::BAD_REQUEST,
            format!("{name} reads no environment variable {key:?}"),
        )
            .into_response();
    }
    {
        let mut settings = app.mcp.lock().unwrap();
        let entry = settings.servers.entry(name).or_default();
        entry.enabled = request.enabled;
        if let Some(command) = request.command {
            entry.command = command.trim().to_string();
        }
        if let Some(url) = request.url {
            entry.url = url.trim().to_string();
        }
        for (key, value) in request.env {
            let value = value
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            if let Some(value) = value {
                entry.env.insert(key, value);
            } else {
                entry.env.remove(&key);
            }
        }
    }
    match app.save_mcp() {
        Ok(()) => Json(mcp_view(&app)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("saving the MCP settings: {error:#}"),
        )
            .into_response(),
    }
}

/// Persist the settings and hand back what the dialog should now show.
fn saved(app: Arc<App>) -> Response {
    match app.save_providers() {
        Ok(()) => Json(providers_view(&app)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("saving provider settings: {error:#}"),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    #[test]
    fn kinds_are_stable_wire_names() {
        let kind = crate::artifacts::Kind::Image;
        assert_eq!(serde_json::to_string(&kind).unwrap(), "\"image\"");
    }

    /// A regenerated output keeps its URL, so it may not be cached: otherwise
    /// the shelf shows the figure from before the last run.
    #[tokio::test]
    async fn artifact_outputs_are_served_no_store() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let outputs = root.path().join(".artifacts/plot/outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        std::fs::write(outputs.join("fig.png"), b"png").unwrap();
        std::fs::write(root.path().join(".artifacts/plot/run.py"), "print(1)").unwrap();

        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            None,
            state.path(),
        );
        app.add(root.path(), None).unwrap();

        let response = artifact_file(
            State(app.clone()),
            UrlPath(("plot".into(), "fig.png".into())),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], NO_STORE);

        let response = artifact_source(State(app), UrlPath("plot".into())).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], NO_STORE);
    }

    /// The editor saves buffers asynchronously, so a buffer that was read
    /// before the agent rewrote the file must be refused, not written.
    #[tokio::test]
    async fn a_stale_buffer_cannot_overwrite_a_source() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".artifacts/paper");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tex"), "one").unwrap();

        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            None,
            state.path(),
        );
        app.add(root.path(), None).unwrap();
        let write = |hash: Option<&'static str>, text: &'static str| {
            let app = app.clone();
            async move {
                let mut headers = HeaderMap::new();
                if let Some(hash) = hash {
                    headers.insert("if-match", hash.parse().unwrap());
                }
                latex_write(
                    State(app),
                    UrlPath(("paper".to_string(), "main.tex".to_string())),
                    headers,
                    Json(WriteRequest { text: text.into() }),
                )
                .await
            }
        };

        let read = latex_read(
            State(app.clone()),
            UrlPath(("paper".to_string(), "main.tex".to_string())),
        )
        .await;
        assert_eq!(read.status(), StatusCode::OK);

        // A hash that is not the disk version loses.
        let stale = write(Some("0000000000000000"), "two").await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        assert_eq!(
            std::fs::read_to_string(dir.join("main.tex")).unwrap(),
            "one"
        );

        // So does creating a file that is already there.
        let duplicate = write(None, "two").await;
        assert_eq!(duplicate.status(), StatusCode::CONFLICT);

        // The version the buffer actually read is accepted.
        let current = crate::latex::read(&dir, "main.tex").unwrap().hash;
        let mut headers = HeaderMap::new();
        headers.insert("if-match", current.parse().unwrap());
        let saved = latex_write(
            State(app.clone()),
            UrlPath(("paper".to_string(), "main.tex".to_string())),
            headers,
            Json(WriteRequest { text: "two".into() }),
        )
        .await;
        assert_eq!(saved.status(), StatusCode::OK);
        assert_eq!(
            std::fs::read_to_string(dir.join("main.tex")).unwrap(),
            "two"
        );

        // `outputs/` is the compiler's, not the editor's.
        assert_eq!(
            latex_write(
                State(app),
                UrlPath(("paper".to_string(), "outputs/x.tex".to_string())),
                HeaderMap::new(),
                Json(WriteRequest { text: "no".into() }),
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
    }

    /// A Regenerate is a run too: it lands in the history and the shelf can
    /// say which run last touched an artifact.
    #[tokio::test]
    async fn a_regenerate_is_recorded_and_attached_to_its_artifact() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".artifacts/plot");
        std::fs::create_dir_all(dir.join("outputs")).unwrap();
        // `python` is /bin/sh here, so `run.py` is a shell script that writes
        // an output, which is what a recorded run has to notice.
        std::fs::write(
            dir.join("run.py"),
            "mkdir -p .artifacts/plot/outputs\necho p > .artifacts/plot/outputs/fig.png\n",
        )
        .unwrap();

        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "/bin/sh".into(),
            None,
            state.path(),
        );
        app.add(root.path(), None).unwrap();

        let response = regenerate(State(app.clone()), UrlPath("plot".into())).await;
        assert_eq!(response.status(), StatusCode::OK);

        let recorded = list_turns(State(app.clone())).await.0;
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].n, 1);
        assert_eq!(recorded[0].kind, crate::turns::Kind::Regenerate);
        assert_eq!(recorded[0].prompt, "regenerate plot");
        assert!(recorded[0].ok);

        let shelf = list_artifacts(State(app)).await.0;
        assert_eq!(shelf.len(), 1);
        assert_eq!(shelf[0].last_turn, Some(1));
    }

    #[tokio::test]
    async fn the_bundle_and_the_report_come_out_of_the_shelf() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".artifacts/plot");
        std::fs::create_dir_all(dir.join("outputs")).unwrap();
        std::fs::write(dir.join("run.py"), "print(1)").unwrap();
        std::fs::write(dir.join("outputs/fig.png"), b"png").unwrap();

        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "/bin/true".into(),
            None,
            state.path(),
        );
        app.add(root.path(), None).unwrap();

        let bundle = export_bundle(State(app.clone())).await;
        assert_eq!(bundle.status(), StatusCode::OK);
        assert_eq!(bundle.headers()[CONTENT_TYPE], "application/zip");
        let bytes = axum::body::to_bytes(bundle.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");

        let report = export_report(State(app)).await;
        assert_eq!(report.status(), StatusCode::OK);
        assert_eq!(report.headers()[CONTENT_TYPE], "text/html; charset=utf-8");
    }

    #[test]
    fn the_bundle_serves_the_shell_and_404s_the_unknown() {
        assert!(lookup("index.html").is_some());
        assert!(lookup("").is_some(), "the root path is the shell");
        assert!(lookup("assets/nope.js").is_none());
        assert!(lookup("../Cargo.toml").is_none());
    }

    #[test]
    fn asset_types_cover_what_vite_emits() {
        assert_eq!(asset_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            asset_type("assets/index-abc.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            asset_type("assets/index-abc.css"),
            "text/css; charset=utf-8"
        );
        assert_eq!(asset_type("assets/geist-latin.woff2"), "font/woff2");
        assert_eq!(asset_type("favicon.svg"), "image/svg+xml");
        assert_eq!(asset_type("mystery"), "application/octet-stream");
    }

    #[test]
    fn home_expansion_only_touches_a_leading_tilde_slash() {
        let home = std::path::Path::new("/home/sci");
        assert_eq!(
            expand_home("~/data/run7", Some(home)),
            PathBuf::from("/home/sci/data/run7")
        );
        assert_eq!(
            expand_home("/srv/data", Some(home)),
            PathBuf::from("/srv/data")
        );
        assert_eq!(expand_home("~data", Some(home)), PathBuf::from("~data"));
        assert_eq!(expand_home("~/data", None), PathBuf::from("~/data"));
    }

    /// The dialog edits one server at a time and never gets a stored key back.
    #[tokio::test]
    async fn mcp_settings_keep_secrets_in_the_daemon() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            None,
            state.path(),
        );
        app.add(root.path(), None).unwrap();

        let response = set_mcp(
            State(app.clone()),
            UrlPath("zotero".into()),
            Json(McpRequest {
                enabled: true,
                command: None,
                url: None,
                env: [("ZOTERO_API_KEY".to_string(), Some("sk-secret".to_string()))].into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let stored = std::fs::read_to_string(state.path().join("mcp.json")).unwrap();
        assert!(stored.contains("sk-secret"), "{stored}");

        // The toggle alone leaves the key alone, and the view never shows it.
        let view = mcp_view(&app);
        let zotero = view
            .servers
            .iter()
            .find(|server| server.name == "zotero")
            .unwrap();
        assert!(zotero.enabled);
        let key = zotero
            .vars
            .iter()
            .find(|var| var.key == "ZOTERO_API_KEY")
            .unwrap();
        assert!(key.set && key.value.is_empty(), "a secret is never sent back");

        let response = set_mcp(
            State(app.clone()),
            UrlPath("zotero".into()),
            Json(McpRequest {
                enabled: false,
                command: None,
                url: None,
                env: [("ZOTERO_API_KEY".to_string(), None)].into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let stored = std::fs::read_to_string(state.path().join("mcp.json")).unwrap();
        assert!(!stored.contains("sk-secret"), "{stored}");

        let unknown = set_mcp(
            State(app.clone()),
            UrlPath("nope".into()),
            Json(McpRequest {
                enabled: true,
                command: None,
                url: None,
                env: Default::default(),
            }),
        )
        .await;
        assert_eq!(unknown.status(), StatusCode::BAD_REQUEST);

        let wrong_var = set_mcp(
            State(app),
            UrlPath("zotero".into()),
            Json(McpRequest {
                enabled: true,
                command: None,
                url: None,
                env: [("NOT_A_VAR".to_string(), Some("x".to_string()))].into(),
            }),
        )
        .await;
        assert_eq!(wrong_var.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn token_matching_accepts_query_and_header() {
        let app = App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            Some("secret".into()),
            std::path::Path::new("/tmp"),
        );
        let request = Request::builder()
            .uri("/api/state?token=secret")
            .body(Body::empty())
            .unwrap();
        assert!(super::token_ok(&app, &request));
        let request = Request::builder()
            .uri("/api/state?token=nope")
            .header("x-token", "secret")
            .body(Body::empty())
            .unwrap();
        assert!(super::token_ok(&app, &request));
        let request = Request::builder()
            .uri("/api/state")
            .body(Body::empty())
            .unwrap();
        assert!(!super::token_ok(&app, &request));
    }
}
