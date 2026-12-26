//! sciencestack: a local daemon that drives `zerostack` through the
//! `zerostack-client-sdk` and serves a web UI on top of it.
//!
//! A project holds many conversations; one of them is the one on screen. The
//! scientist picks a permission level once; from there every turn runs headless
//! (`-p`) and unattended.

mod artifacts;
mod export;
mod files;
mod latex;
mod mcp;
mod providers;
mod server;
mod turn;
mod turns;
mod watch;

use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use zerostack_client_sdk::{Binary, PermissionMode};

/// Session name every conversation in a project carries.
pub const SESSION_NAME: &str = "sciencestack";

/// How the agent is allowed to act during a turn. Chosen once per conversation
/// and applied as a zerostack permission flag on every headless run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Reads only; writes, edits and bash are denied.
    ReadOnly,
    /// Auto-accept everything inside the project directory.
    #[default]
    AcceptAll,
    /// Allow everything except destructive bash commands.
    Yolo,
    /// No checks at all.
    Unchecked,
}

impl Access {
    fn permission(self) -> PermissionMode {
        match self {
            Access::ReadOnly => PermissionMode::ReadOnly,
            Access::AcceptAll => PermissionMode::AcceptAll,
            Access::Yolo => PermissionMode::Yolo,
            Access::Unchecked => PermissionMode::DangerouslySkipPermissions,
        }
    }
}

/// One conversation this project has had, as the sidebar lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRef {
    pub id: String,
    /// The first prompt of the session, as a one-line label.
    pub title: String,
    /// Unix seconds of the last turn in it.
    pub updated: u64,
}

/// Mutable daemon state, shared by every request handler.
#[derive(Default)]
pub struct Inner {
    /// Id of the zerostack session the next turn continues; `None` means the
    /// next turn opens a fresh conversation.
    pub session: Option<String>,
    /// Every conversation this project has had, newest first.
    pub sessions: Vec<SessionRef>,
    pub access: Access,
    /// True while a turn (or a regenerate) owns the project.
    pub running: bool,
    /// Live stdout of the running turn; the tail of it once the turn ends.
    pub stream: String,
    pub stderr: String,
    pub error: Option<String>,
    /// Bumped whenever a turn finishes, so pollers know to refresh.
    pub turn: u64,
    /// Every run this project has had, newest first.
    pub turns: Vec<turns::Turn>,
}

impl Inner {
    /// Append a run to the history under the next sequence number.
    pub fn record_turn(&mut self, mut turn: turns::Turn) {
        turn.n = self.turns.first().map(|newest| newest.n + 1).unwrap_or(1);
        self.turns.insert(0, turn);
        self.turns.truncate(turns::MAX_TURNS);
    }

    /// Point the project at the session a turn just produced or continued,
    /// labelling a new one with the prompt that opened it.
    pub fn record_session(&mut self, id: &str, prompt: &str, now: u64) {
        self.session = Some(id.to_string());
        match self.sessions.iter_mut().find(|session| session.id == id) {
            Some(existing) => existing.updated = now,
            None => self.sessions.push(SessionRef {
                id: id.to_string(),
                title: title_of(prompt),
                updated: now,
            }),
        }
        self.sessions
            .sort_by_key(|session| std::cmp::Reverse(session.updated));
    }
}

/// One line, short enough for the sidebar.
fn title_of(prompt: &str) -> String {
    let line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 60 {
        return line;
    }
    let cut: String = line.chars().take(60).collect();
    format!("{}…", cut.trim_end())
}

/// Unix seconds, for the ages the sidebar prints.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// One project directory the daemon drives: its own conversation, its own
/// artifact shelf, its own headless `zerostack`.
pub struct Project {
    pub id: String,
    pub root: PathBuf,
    pub artifacts: PathBuf,
    pub binary: Binary,
    pub python: String,
    state_file: PathBuf,
    pub inner: Mutex<Inner>,
}

#[derive(Default, Serialize, Deserialize)]
struct Persisted {
    /// The conversation the next turn continues.
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    sessions: Vec<SessionRef>,
    #[serde(default)]
    access: Option<Access>,
    #[serde(default)]
    turns: Vec<turns::Turn>,
}

impl Project {
    /// Prepare a project directory (artifact root, `AGENTS.md` convention) and
    /// pick up the conversation the last run left behind.
    fn open(
        root: &Path,
        artifacts: Option<&Path>,
        binary: &Binary,
        python: &str,
    ) -> Result<Arc<Project>> {
        let root = root
            .canonicalize()
            .with_context(|| format!("project directory {} does not exist", root.display()))?;
        if !root.is_dir() {
            bail!("{} is not a directory", root.display());
        }
        let artifacts = artifacts.unwrap_or(&root.join(".artifacts")).to_path_buf();
        fs::create_dir_all(&artifacts)
            .with_context(|| format!("creating {}", artifacts.display()))?;
        ensure_agents_md(&root)?;
        let state_dir = root.join(".sciencestack");
        fs::create_dir_all(&state_dir)?;
        let persisted: Persisted = fs::read_to_string(state_dir.join("state.json"))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut sessions = persisted.sessions;
        // A state file from before the session list existed carries a single
        // conversation; give it a label from its own transcript.
        if sessions.is_empty()
            && let Some(id) = &persisted.session
        {
            sessions.push(SessionRef {
                id: id.clone(),
                title: title_from_store(id),
                updated: 0,
            });
        }
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated));
        Ok(Arc::new(Project {
            id: project_id(&root),
            state_file: state_dir.join("state.json"),
            root,
            artifacts,
            binary: binary.clone(),
            python: python.to_string(),
            inner: Mutex::new(Inner {
                session: persisted.session,
                sessions,
                access: persisted.access.unwrap_or_default(),
                turns: persisted.turns,
                ..Inner::default()
            }),
        }))
    }

    /// Persist the conversations across daemon restarts.
    pub fn save(&self) {
        let inner = self.inner.lock().unwrap();
        let persisted = Persisted {
            session: inner.session.clone(),
            sessions: inner.sessions.clone(),
            access: Some(inner.access),
            turns: inner.turns.clone(),
        };
        drop(inner);
        if let Ok(json) = serde_json::to_string_pretty(&persisted) {
            let _ = fs::write(&self.state_file, json);
        }
    }

    /// Append one run to the history and persist it.
    pub fn record(&self, turn: turns::Turn) {
        self.inner.lock().unwrap().record_turn(turn);
        self.save();
    }
}

/// The daemon: the shared zerostack binary plus every project it can drive.
/// Exactly one project is current; switching is a registry update.
pub struct App {
    pub binary: Binary,
    pub python: String,
    pub token: Option<String>,
    registry_file: PathBuf,
    registry: Mutex<Registry>,
    /// Provider, model and API keys the UI set, shared with running turns.
    pub providers: Arc<Mutex<providers::Settings>>,
    providers_file: PathBuf,
    /// MCP servers the UI enabled, shared with running turns.
    pub mcp: Arc<Mutex<mcp::Settings>>,
    mcp_file: PathBuf,
    /// LaTeX compile jobs, one per artifact, superseded as the editor saves.
    pub latex: latex::Jobs,
    /// Watched source versions, so the editor hears about the agent's edits.
    pub watch: watch::Watcher,
}

#[derive(Default)]
struct Registry {
    projects: Vec<Arc<Project>>,
    current: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct PersistedRegistry {
    #[serde(default)]
    current: String,
    #[serde(default)]
    projects: Vec<PersistedProject>,
}

#[derive(Serialize, Deserialize)]
struct PersistedProject {
    root: PathBuf,
    artifacts: PathBuf,
}

impl App {
    /// Load the registry, dropping entries whose directory has gone away.
    fn load(binary: Binary, python: String, token: Option<String>, state_dir: &Path) -> Arc<App> {
        let registry_file = state_dir.join("projects.json");
        let persisted: PersistedRegistry = fs::read_to_string(&registry_file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut projects = Vec::new();
        let mut current = 0;
        for entry in persisted.projects {
            match Project::open(&entry.root, Some(&entry.artifacts), &binary, &python) {
                Ok(project) => {
                    if project.id == persisted.current {
                        current = projects.len();
                    }
                    projects.push(project);
                }
                Err(error) => {
                    eprintln!("sciencestack: skipping {}: {error:#}", entry.root.display());
                }
            }
        }
        let providers_file = state_dir.join("providers.json");
        let mcp_file = state_dir.join("mcp.json");
        Arc::new(App {
            binary,
            python,
            token,
            registry_file,
            registry: Mutex::new(Registry { projects, current }),
            providers: Arc::new(Mutex::new(providers::Settings::load(&providers_file))),
            providers_file,
            mcp: Arc::new(Mutex::new(mcp::Settings::load(&mcp_file))),
            mcp_file,
            latex: latex::Jobs::new(),
            watch: watch::Watcher::new(),
        })
    }

    /// Persist the provider settings after the UI changed them.
    pub fn save_providers(&self) -> Result<()> {
        let settings = self.providers.lock().unwrap().clone();
        settings.save(&self.providers_file)
    }

    /// Persist the MCP choices and hand the OAuth ones to zerostack's config.
    pub fn save_mcp(&self) -> Result<()> {
        let settings = self.mcp.lock().unwrap().clone();
        settings.save(&self.mcp_file)?;
        mcp::sync_config(&settings)
    }

    /// The project every request without an explicit id operates on. There is
    /// always at least one: startup adds one and the current one cannot be
    /// removed.
    pub fn current(&self) -> Arc<Project> {
        let registry = self.registry.lock().unwrap();
        registry.projects[registry.current].clone()
    }

    pub fn projects(&self) -> Vec<Arc<Project>> {
        self.registry.lock().unwrap().projects.clone()
    }

    pub fn find(&self, id: &str) -> Option<Arc<Project>> {
        self.projects().into_iter().find(|project| project.id == id)
    }

    /// Add a directory (or re-select it if it is already known).
    pub fn add(&self, root: &Path, artifacts: Option<&Path>) -> Result<Arc<Project>> {
        let root = root
            .canonicalize()
            .with_context(|| format!("project directory {} does not exist", root.display()))?;
        let id = project_id(&root);
        let mut registry = self.registry.lock().unwrap();
        let index = match registry.projects.iter().position(|p| p.id == id) {
            Some(index) => index,
            None => {
                let project = Project::open(&root, artifacts, &self.binary, &self.python)?;
                registry.projects.push(project);
                registry.projects.len() - 1
            }
        };
        // Whether new or already known, adding it also switches to it, so
        // `--project` and the UI share one path.
        registry.current = index;
        let project = registry.projects[index].clone();
        drop(registry);
        self.save();
        Ok(project)
    }

    pub fn select(&self, id: &str) -> bool {
        let mut registry = self.registry.lock().unwrap();
        let Some(index) = registry.projects.iter().position(|p| p.id == id) else {
            return false;
        };
        registry.current = index;
        drop(registry);
        self.save();
        true
    }

    /// Forget a project without touching its files. The project in use stays:
    /// the daemon always drives something.
    pub fn remove(&self, id: &str) -> Result<()> {
        let mut registry = self.registry.lock().unwrap();
        let Some(index) = registry.projects.iter().position(|p| p.id == id) else {
            bail!("no such project");
        };
        if index == registry.current {
            bail!("the project in use cannot be removed");
        }
        if registry.projects[index].inner.lock().unwrap().running {
            bail!("an agent is running in that project");
        }
        registry.projects.remove(index);
        if index < registry.current {
            registry.current -= 1;
        }
        drop(registry);
        self.save();
        Ok(())
    }

    /// Persist the project list and which one is current.
    pub fn save(&self) {
        let registry = self.registry.lock().unwrap();
        let persisted = PersistedRegistry {
            current: registry
                .projects
                .get(registry.current)
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            projects: registry
                .projects
                .iter()
                .map(|project| PersistedProject {
                    root: project.root.clone(),
                    artifacts: project.artifacts.clone(),
                })
                .collect(),
        };
        drop(registry);
        if let Some(parent) = self.registry_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&persisted) {
            let _ = fs::write(&self.registry_file, json);
        }
    }
}

/// A stable project id: FNV-1a of its canonical root, so the UI can address it
/// across restarts without a database.
fn project_id(root: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The first prompt of a session file: a label for a conversation whose state
/// file predates the session list.
fn title_from_store(id: &str) -> String {
    use zerostack_client_sdk::sessions::{MessageRole, SessionStore};
    let fallback = || "untitled session".to_string();
    let Ok(record) = SessionStore::discover().load(id) else {
        return fallback();
    };
    record
        .messages
        .iter()
        .find(|message| matches!(message.role, MessageRole::User))
        .map(|message| title_of(&message.content))
        .unwrap_or_else(fallback)
}

/// Where the daemon keeps the things it owns rather than any project: the
/// project registry, the token and the provider settings.
fn default_state_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir).join("sciencestack"));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .context("HOME is not set; pass --state-dir")?;
    Ok(PathBuf::from(home).join(".sciencestack"))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(());
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    let mut host = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut port: u16 = 7717;
    let mut token: Option<String> = None;
    let mut python = if cfg!(windows) { "python" } else { "python3" }.to_string();
    let mut artifacts: Option<PathBuf> = None;
    let mut state_dir: Option<PathBuf> = None;

    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| -> Result<String> {
            it.next()
                .cloned()
                .with_context(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--project" => roots.push(PathBuf::from(value("--project")?)),
            "--port" => {
                port = value("--port")?
                    .parse()
                    .context("--port expects a number")?
            }
            "--host" => host = value("--host")?.parse().context("--host expects an IP")?,
            "--token" => token = Some(value("--token")?),
            "--python" => python = value("--python")?,
            "--artifacts-dir" => artifacts = Some(PathBuf::from(value("--artifacts-dir")?)),
            "--state-dir" => state_dir = Some(PathBuf::from(value("--state-dir")?)),
            other => bail!("unknown argument {other:?} (try --help)"),
        }
    }

    let state_dir = match state_dir {
        Some(dir) => dir,
        None => default_state_dir()?,
    };
    fs::create_dir_all(&state_dir)
        .with_context(|| format!("creating state directory {}", state_dir.display()))?;

    let binary = Binary::discover()
        .context("zerostack was not found on PATH; install it or set ZS_BIN to the binary")?;

    // Reaching the UI means reaching a shell on this machine, so anything but
    // loopback needs a token. Generated once and kept next to the registry, so
    // every project shares it and the URL survives a restart.
    let token = match token {
        Some(token) => Some(token),
        None if host.is_loopback() => None,
        None => Some(load_or_create_token(&state_dir)?),
    };

    let app = App::load(binary, python, token, &state_dir);

    // `--project` may be repeated; the last one wins. Without it, the registry
    // decides, and an empty registry falls back to the working directory.
    if roots.is_empty() {
        if app.projects().is_empty() {
            app.add(&std::env::current_dir()?, artifacts.as_deref())?;
        }
    } else {
        for root in roots {
            app.add(&root, artifacts.as_deref())?;
        }
    }

    let addr = SocketAddr::new(host, port);
    println!("sciencestack: {}", app.current().root.display());
    println!("open   http://{addr}/{}", token_query(&app.token));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("binding {addr}"))?;
        // The editor is edited from both sides, so something has to watch.
        tokio::spawn(watch::run(app.clone()));
        axum::serve(listener, server::router(app)).await?;
        Ok::<(), anyhow::Error>(())
    })
}

fn token_query(token: &Option<String>) -> String {
    match token {
        Some(token) => format!("?token={token}"),
        None => String::new(),
    }
}

fn load_or_create_token(state_dir: &Path) -> Result<String> {
    let path = state_dir.join("token");
    if let Ok(existing) = fs::read_to_string(&path) {
        let existing = existing.trim().to_string();
        if !existing.is_empty() {
            return Ok(existing);
        }
    }
    let token = random_hex();
    fs::write(&path, &token)?;
    Ok(token)
}

fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        // No /dev/urandom: fall back to something unpredictable enough for a
        // LAN-scoped token rather than failing the whole startup.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let seed = format!("{nanos}{}", std::process::id());
        for (slot, byte) in bytes.iter_mut().zip(seed.bytes()) {
            *slot = byte;
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const BEGIN: &str = "<!-- sciencestack:begin -->";
const END: &str = "<!-- sciencestack:end -->";

const CONVENTION: &str = r#"## Artifacts (sciencestack)

The user is a scientist. Every figure, table or other result you show them must
be reproducible from a script that can be re-run on its own, because the UI
offers a **Regenerate** button per artifact that runs it.

- One artifact = one directory: `.artifacts/<name>/` (kebab-case name).
- The generator is `.artifacts/<name>/run.py`: a standalone Python script.
- Write its output files only to `.artifacts/<name>/outputs/`.
- `run.py` is executed from the project root as
  `python3 .artifacts/<name>/run.py`, with no arguments, so use paths relative
  to the project root.
- Re-running `run.py` on an empty `outputs/` directory must reproduce every
  file, so keep everything it needs in the script: no notebook state, no
  variables left over from an earlier command.
- When an artifact reads another artifact's output, say so in
  `.artifacts/<name>/artifact.json`:
  `{"description": "one line for the report", "inputs": ["../other/outputs/table.csv"]}`.
  Input paths are relative to the artifact's own directory. Regenerate rebuilds
  declared dependencies first, so nothing else may be leaned on.
- A LaTeX artifact keeps its sources next to `run.py`: `main.tex` as the
  document the UI compiles, plus `refs.bib` and any `sections/*.tex` it inputs.
  The UI edits those files in place, so edit them rather than rewriting them
  from scratch, and let the compiled PDF land in `outputs/`.
- Mention the artifact name in your answer so the user can find it in the
  shelf."#;

/// Make sure the project's `AGENTS.md` carries the artifact convention. The
/// block is fenced by markers, so re-running this replaces it instead of
/// appending a second copy and leaves the rest of the file alone.
fn ensure_agents_md(project: &Path) -> Result<()> {
    let path = project.join("AGENTS.md");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let block = format!("{BEGIN}\n{CONVENTION}\n{END}");
    let updated = match (existing.find(BEGIN), existing.find(END)) {
        (Some(start), Some(end)) if end > start => {
            format!(
                "{}{block}{}",
                &existing[..start],
                &existing[end + END.len()..]
            )
        }
        _ if existing.trim().is_empty() => format!("{block}\n"),
        _ => format!("{}\n\n{block}\n", existing.trim_end()),
    };
    if updated != existing {
        fs::write(&path, updated).with_context(|| format!("updating {}", path.display()))?;
    }
    Ok(())
}

const USAGE: &str = "\
sciencestack — a local web workbench that drives zerostack

USAGE:
    sciencestack [OPTIONS]

OPTIONS:
    --project <DIR>        project to drive; repeat for several [default: registry, else cwd]
    --state-dir <DIR>      daemon state: project registry and token
                           [default: $XDG_STATE_HOME/sciencestack, else ~/.sciencestack]
    --host <IP>            bind address [default: 127.0.0.1]
    --port <PORT>          bind port [default: 7717]
    --token <TOKEN>        require ?token=TOKEN; generated when --host is not loopback
    --python <EXE>         interpreter used by Regenerate [default: python3]
    --artifacts-dir <DIR>  artifact root for the projects named on the command line
                           [default: <project>/.artifacts]";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_md_is_created_then_replaced_in_place() {
        let dir = tempfile::tempdir().unwrap();
        ensure_agents_md(dir.path()).unwrap();
        let first = fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
        assert!(first.starts_with(BEGIN));

        fs::write(
            dir.path().join("AGENTS.md"),
            format!("intro\n\n{BEGIN}\nstale\n{END}\noutro\n"),
        )
        .unwrap();
        ensure_agents_md(dir.path()).unwrap();
        let second = fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
        assert_eq!(second.matches(BEGIN).count(), 1);
        assert!(!second.contains("stale"));
        assert!(second.contains("intro") && second.contains("outro"));
    }

    #[test]
    fn agents_md_keeps_existing_content() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("AGENTS.md"), "# My notes\n").unwrap();
        ensure_agents_md(dir.path()).unwrap();
        let text = fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
        assert!(text.starts_with("# My notes"));
        assert!(text.contains(BEGIN));
    }

    fn app_with_state(state: &Path) -> Arc<App> {
        App::load(Binary::at("/bin/true"), "python3".into(), None, state)
    }

    #[test]
    fn registry_remembers_projects_and_the_current_one() {
        let state = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();

        let app = app_with_state(state.path());
        app.add(first.path(), None).unwrap();
        app.add(second.path(), None).unwrap();
        let second_root = second.path().canonicalize().unwrap();
        assert_eq!(app.current().root, second_root);

        // A restart with the same state directory keeps both, current included.
        let app = app_with_state(state.path());
        assert_eq!(app.projects().len(), 2);
        assert_eq!(app.current().root, second_root);

        let missing = app.select("nope");
        assert!(!missing);
        let first_id = app.projects()[0].id.clone();
        assert!(app.select(&first_id));
        assert_eq!(app.current().id, first_id);

        // Adding a known project again switches to it instead of duplicating.
        app.add(second.path(), None).unwrap();
        assert_eq!(app.projects().len(), 2);
        assert_eq!(app.current().root, second_root);
    }

    #[test]
    fn each_project_gets_its_own_conversation_and_convention() {
        let state = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let app = app_with_state(state.path());
        app.add(first.path(), None).unwrap();
        app.add(second.path(), None).unwrap();

        let (a, b) = (&app.projects()[0], &app.projects()[1]);
        assert_ne!(a.id, b.id);
        assert!(a.root.join(".artifacts").is_dir());
        assert!(a.root.join("AGENTS.md").is_file());
        assert!(b.root.join(".artifacts").is_dir());

        a.inner.lock().unwrap().session = Some("aaa".into());
        a.inner.lock().unwrap().access = Access::ReadOnly;
        b.save();
        a.save();
        let reopened = app_with_state(state.path());
        let a = reopened.find(&a.id).unwrap();
        let b = reopened.find(&b.id).unwrap();
        assert_eq!(a.inner.lock().unwrap().session.as_deref(), Some("aaa"));
        assert_eq!(a.inner.lock().unwrap().access, Access::ReadOnly);
        assert_eq!(b.inner.lock().unwrap().session, None);
        assert_eq!(b.inner.lock().unwrap().access, Access::AcceptAll);
    }

    #[test]
    fn the_project_in_use_cannot_be_removed() {
        let state = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let app = app_with_state(state.path());
        app.add(first.path(), None).unwrap();
        app.add(second.path(), None).unwrap();

        let current = app.current().id.clone();
        assert!(app.remove(&current).is_err());

        let other = app.projects()[0].id.clone();
        app.remove(&other).unwrap();
        assert_eq!(app.projects().len(), 1);
        assert_eq!(app.current().id, current);
        assert!(app.remove("nope").is_err());
        // The forgotten project keeps its files.
        assert!(first.path().join("AGENTS.md").is_file());
    }

    #[test]
    fn token_is_stable_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create_token(dir.path()).unwrap();
        let second = load_or_create_token(dir.path()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 32);
    }

    fn a_turn(prompt: &str, artifacts: Vec<&str>) -> turns::Turn {
        turns::Turn {
            n: 0,
            kind: turns::Kind::Prompt,
            prompt: prompt.into(),
            session: Some("s1".into()),
            access: Access::AcceptAll,
            started: 10,
            finished: 20,
            ok: true,
            code: Some(0),
            error: None,
            artifacts: artifacts.into_iter().map(str::to_string).collect(),
        }
    }

    #[test]
    fn runs_are_numbered_newest_first_and_trimmed() {
        let mut inner = Inner::default();
        for expected in 1..=turns::MAX_TURNS as u64 + 5 {
            inner.record_turn(a_turn("plot the thing", vec!["plot"]));
            assert_eq!(inner.turns.first().unwrap().n, expected);
        }
        assert_eq!(inner.turns.len(), turns::MAX_TURNS);
        assert_eq!(inner.turns.last().unwrap().n, 6);
    }

    #[test]
    fn run_history_outlives_a_restart() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let app = app_with_state(state.path());
        let project = app.add(root.path(), None).unwrap();
        project.record(a_turn("first", vec![]));
        project.record(a_turn("second", vec!["plot"]));

        let reopened = app_with_state(state.path());
        let reopened = reopened.find(&project.id).unwrap();
        let turns = reopened.inner.lock().unwrap().turns.clone();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].n, 2);
        assert_eq!(turns[0].prompt, "second");
        assert_eq!(turns[0].artifacts, vec!["plot".to_string()]);
        assert_eq!(turns[1].n, 1);
        assert_eq!(turns[1].session.as_deref(), Some("s1"));
    }
}
