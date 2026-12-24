//! The LaTeX editor's half of the daemon: the text files inside an artifact,
//! versioned writes, and the compile job that turns a `main.tex` into a PDF.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::task::AbortHandle;

use crate::App;
use crate::artifacts::safe_join;

/// A compile gets two minutes; a paper that takes longer is not a preview.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// Editing a 2 MiB `.tex` in a textarea is already unreasonable.
const MAX_SOURCE_BYTES: u64 = 2 << 20;
const MAX_DEPTH: usize = 4;
const MAX_SOURCES: usize = 200;
const SOURCE_EXTENSIONS: [&str; 5] = ["tex", "bib", "sty", "cls", "ltx"];

/// One editable file in an artifact, as the file list shows it.
#[derive(Debug, Serialize)]
pub struct SourceFile {
    /// Path inside the artifact directory, with `/` separators.
    pub path: String,
    pub size: u64,
    /// Unix milliseconds, so an edited file sorts above the rest.
    pub mtime: u64,
    pub hash: String,
}

/// A file's contents plus the version they are: `hash` is what a write has to
/// quote back, so a stale buffer cannot silently overwrite the agent's edit.
#[derive(Debug, Serialize)]
pub struct SourceText {
    pub path: String,
    pub mtime: u64,
    pub hash: String,
    pub text: String,
}

/// The outcome of a write: either the new version, or the one on disk that won.
pub enum Written {
    Saved(SourceText),
    Conflict(SourceText),
}

#[derive(Debug, Serialize, Clone)]
pub struct Diagnostic {
    /// File the compiler blamed, relative to the artifact; `None` when the log
    /// only gave a line (`l.42`) with no file.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub severity: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct CompileView {
    pub job: u64,
    /// `running`, `ok` or `failed`.
    pub state: &'static str,
    pub ok: bool,
    pub log: String,
    pub diagnostics: Vec<Diagnostic>,
    /// Path inside `outputs/` of the PDF the run produced.
    pub pdf: Option<String>,
    /// Unix milliseconds; zero while the job is still running.
    pub finished: u64,
}

#[derive(Debug, Serialize, Clone)]
pub struct EngineView {
    pub name: String,
    pub version: String,
}

/// One compile job per artifact, plus the handle that can kill it when a newer
/// compile supersedes it.
struct Job {
    view: CompileView,
    abort: Option<AbortHandle>,
}

/// Compile jobs, keyed by `project/artifact`. Single-flight: a new request
/// replaces the running job instead of queueing behind it, because the editor
/// compiles on every pause in typing.
#[derive(Default)]
pub struct Jobs {
    inner: Mutex<BTreeMap<String, Job>>,
    next: AtomicU64,
}

impl Jobs {
    pub fn new() -> Jobs {
        Jobs::default()
    }

    /// The last or current job for an artifact, if it was ever compiled.
    pub fn view(&self, key: &str) -> Option<CompileView> {
        self.inner.lock().unwrap().get(key).map(|job| job.view.clone())
    }
}

/// Why a path is not editable: hidden, generated, or not a LaTeX source.
pub fn source_path(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    if path.components().any(|component| match component {
        Component::Normal(name) => name.to_string_lossy().starts_with('.'),
        _ => true,
    }) {
        return None;
    }
    if path
        .components()
        .next()
        .is_some_and(|first| first.as_os_str() == OsStr::new("outputs"))
    {
        return None;
    }
    if !is_source(path) {
        return None;
    }
    safe_join(root, relative)
}

fn is_source(path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    SOURCE_EXTENSIONS.contains(&extension.as_str())
}

/// Every editable source in an artifact, `main.tex` first.
pub fn sources(dir: &Path) -> Vec<SourceFile> {
    let mut files: Vec<SourceFile> = walk(dir)
        .into_iter()
        .map(|(path, relative)| SourceFile {
            size: size_of(&path),
            mtime: mtime_ms(&path),
            hash: hash_of(&fs::read(&path).unwrap_or_default()),
            path: relative,
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if let Some(index) = files.iter().position(|file| file.path == "main.tex") {
        let main = files.remove(index);
        files.insert(0, main);
    }
    files
}

/// Path → (mtime, size) for every source: cheap enough to poll, and all the
/// watcher needs to notice that a file changed.
pub fn stamps(dir: &Path) -> BTreeMap<String, (u64, u64)> {
    walk(dir)
        .into_iter()
        .map(|(path, relative)| (relative, (mtime_ms(&path), size_of(&path))))
        .collect()
}

fn walk(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    collect(dir, "", 0, &mut out);
    out
}

fn collect(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<(PathBuf, String)>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_SOURCES {
            return;
        }
        let Some(name) = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            // `outputs/` is what the compiler writes, never what it reads.
            if depth == 0 && name == "outputs" {
                continue;
            }
            collect(&path, &relative, depth + 1, out);
            continue;
        }
        if is_source(&path) {
            out.push((path, relative));
        }
    }
}

fn size_of(path: &Path) -> u64 {
    fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn mtime_ms(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// FNV-1a, the same hash the project ids use: content -> version.
fn hash_of(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn read(dir: &Path, relative: &str) -> Result<SourceText> {
    let target = source_path(dir, relative).context("not an editable source")?;
    let bytes = fs::read(&target).with_context(|| format!("reading {relative}"))?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        bail!("{relative} is too large to edit");
    }
    Ok(SourceText {
        path: relative.to_string(),
        mtime: mtime_ms(&target),
        hash: hash_of(&bytes),
        text: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Write a source, refusing to clobber a version the caller never saw.
///
/// `if_match` is the hash the buffer was based on; `"*"` or `None` means the
/// file is new, so anything already on disk is a conflict.
pub fn write(dir: &Path, relative: &str, text: &str, if_match: Option<&str>) -> Result<Written> {
    let target = source_path(dir, relative).context("not an editable source")?;
    if text.len() as u64 > MAX_SOURCE_BYTES {
        bail!("{relative} is too large to edit");
    }
    let creating = matches!(if_match, None | Some("*"));
    match fs::read(&target) {
        Ok(bytes) if creating => {
            return Ok(Written::Conflict(disk_version(relative, &target, &bytes)));
        }
        Ok(bytes) if Some(hash_of(&bytes)) != if_match.map(str::to_string) => {
            return Ok(Written::Conflict(disk_version(relative, &target, &bytes)));
        }
        Ok(_) => {}
        Err(_) if creating => {}
        Err(_) => bail!("{relative} is no longer on disk"),
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    // Write beside the file under a hidden name (the watcher ignores those) and
    // rename, so a poll never sees half a document.
    let temp = target.with_file_name(format!(
        ".{}.tmp",
        target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    fs::write(&temp, text).with_context(|| format!("writing {relative}"))?;
    fs::rename(&temp, &target).with_context(|| format!("writing {relative}"))?;
    Ok(Written::Saved(SourceText {
        path: relative.to_string(),
        mtime: mtime_ms(&target),
        hash: hash_of(text.as_bytes()),
        text: text.to_string(),
    }))
}

fn disk_version(relative: &str, target: &Path, bytes: &[u8]) -> SourceText {
    SourceText {
        path: relative.to_string(),
        mtime: mtime_ms(target),
        hash: hash_of(bytes),
        text: String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn remove(dir: &Path, relative: &str) -> Result<()> {
    let target = source_path(dir, relative).context("not an editable source")?;
    fs::remove_file(&target).with_context(|| format!("removing {relative}"))
}

/// The first LaTeX engine on this machine, or `None` when the editor cannot
/// compile anything. Detected once: the answer does not change while the
/// daemon runs.
pub fn engine() -> Option<EngineView> {
    static CACHE: OnceLock<Option<EngineView>> = OnceLock::new();
    CACHE.get_or_init(detect).clone()
}

fn detect() -> Option<EngineView> {
    for (name, flag) in [("tectonic", "--version"), ("latexmk", "-v"), ("pdflatex", "--version")] {
        let probed = std::process::Command::new(name)
            .arg(flag)
            .stdin(Stdio::null())
            .output();
        if let Ok(output) = probed
            && output.status.success()
        {
            let version = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or(name)
                .trim()
                .to_string();
            return Some(EngineView {
                name: name.to_string(),
                version,
            });
        }
    }
    None
}

/// The document to compile: `main.tex` if it exists, else the shallowest `.tex`.
fn main_tex(dir: &Path) -> Option<String> {
    let sources = sources(dir);
    if sources.iter().any(|file| file.path == "main.tex") {
        return Some("main.tex".to_string());
    }
    sources
        .into_iter()
        .filter(|file| file.path.ends_with(".tex"))
        .min_by_key(|file| file.path.matches('/').count())
        .map(|file| file.path)
}

/// Start (or supersede) a compile of one artifact and return its job.
pub fn start(app: Arc<App>, name: &str) -> Result<CompileView> {
    let project = app.current();
    let dir = project.artifacts.join(name);
    if !dir.is_dir() {
        bail!("no artifact named {name:?}");
    }
    let main = main_tex(&dir).context("no .tex file to compile in this artifact")?;
    let engine = engine().context("no LaTeX engine found: install tectonic, latexmk or pdflatex")?;

    let key = format!("{}/{}", project.id, name);
    let job = app.latex.next.fetch_add(1, Ordering::Relaxed) + 1;
    let view = CompileView {
        job,
        state: "running",
        ok: false,
        log: String::new(),
        diagnostics: Vec::new(),
        pdf: None,
        finished: 0,
    };
    let superseded = {
        let mut inner = app.latex.inner.lock().unwrap();
        inner
            .insert(
                key.clone(),
                Job {
                    view: view.clone(),
                    abort: None,
                },
            )
            .and_then(|previous| previous.abort)
    };
    if let Some(abort) = superseded {
        abort.abort();
    }

    let handle = tokio::spawn(compile_job(app.clone(), key, job, engine.name, dir, main));
    let mut inner = app.latex.inner.lock().unwrap();
    if let Some(entry) = inner.get_mut(&format!("{}/{}", project.id, name))
        && entry.view.job == job
    {
        entry.abort = Some(handle.abort_handle());
    }
    Ok(view)
}

async fn compile_job(
    app: Arc<App>,
    key: String,
    job: u64,
    engine: String,
    dir: PathBuf,
    main: String,
) {
    let view = match run(&engine, &dir, &main).await {
        Ok((ok, log)) => CompileView {
            job,
            state: if ok { "ok" } else { "failed" },
            ok,
            diagnostics: diagnostics(&log),
            pdf: if ok { newest_pdf(&dir) } else { None },
            log: tail(&log, 200_000),
            finished: now_ms(),
        },
        Err(error) => CompileView {
            job,
            state: "failed",
            ok: false,
            log: format!("{error:#}"),
            diagnostics: Vec::new(),
            pdf: None,
            finished: now_ms(),
        },
    };
    let mut inner = app.latex.inner.lock().unwrap();
    // A superseded job that ran to completion must not overwrite the newer one.
    if let Some(entry) = inner.get_mut(&key)
        && entry.view.job == job
    {
        entry.view = view;
        entry.abort = None;
    }
}

async fn run(engine: &str, dir: &Path, main: &str) -> Result<(bool, String)> {
    fs::create_dir_all(dir.join("outputs"))?;
    // pdflatex needs a second pass for the cross-references it wrote; the
    // other two resolve what they need themselves.
    let passes = if engine == "pdflatex" { 2 } else { 1 };
    let mut log = String::new();
    let mut ok = false;
    for _ in 0..passes {
        let mut command = command(engine, main, dir);
        let output = tokio::time::timeout(COMPILE_TIMEOUT, command.output())
            .await
            .with_context(|| format!("{engine} timed out after {COMPILE_TIMEOUT:?}"))?
            .with_context(|| format!("running {engine}"))?;
        log.push_str(&String::from_utf8_lossy(&output.stdout));
        log.push_str(&String::from_utf8_lossy(&output.stderr));
        ok = output.status.success();
        if !ok {
            break;
        }
    }
    Ok((ok, log))
}

fn command(engine: &str, main: &str, dir: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(engine);
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    match engine {
        "tectonic" => {
            command.args(["-X", "compile", main, "--outdir", "outputs", "--keep-logs"]);
        }
        "latexmk" => {
            command.args([
                "-pdf",
                "-interaction=nonstopmode",
                "-file-line-error",
                "-outdir=outputs",
                main,
            ]);
        }
        _ => {
            command.args([
                "-interaction=nonstopmode",
                "-file-line-error",
                "-output-directory=outputs",
                main,
            ]);
        }
    }
    command
}

/// The newest PDF under `outputs/`, relative to it — what the preview shows.
fn newest_pdf(dir: &Path) -> Option<String> {
    let outputs = dir.join("outputs");
    let mut found: Option<(u64, String)> = None;
    for entry in fs::read_dir(&outputs).ok()?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_pdf = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
        if !is_pdf {
            continue;
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        let stamp = mtime_ms(&path);
        if found.as_ref().is_none_or(|(best, _)| stamp > *best) {
            found = Some((stamp, name));
        }
    }
    found.map(|(_, name)| name)
}

/// Turn a compiler log into a list the editor can put next to a line.
pub fn diagnostics(log: &str) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = Vec::new();
    let mut bare: Option<usize> = None;
    for raw in log.lines() {
        let mut line = raw.trim();
        let mut forced: Option<&'static str> = None;
        if let Some(rest) = line.strip_prefix("error: ") {
            line = rest;
            forced = Some("error");
        } else if let Some(rest) = line.strip_prefix("warning: ") {
            line = rest;
            forced = Some("warning");
        }
        if let Some((path, number, message)) = file_line(line) {
            out.push(Diagnostic {
                path: Some(path),
                line: Some(number),
                severity: forced.unwrap_or_else(|| severity_of(message)),
                message: message.to_string(),
            });
            bare = None;
            continue;
        }
        if let Some(message) = line.strip_prefix("! ") {
            out.push(Diagnostic {
                path: None,
                line: None,
                severity: "error",
                message: message.trim().to_string(),
            });
            bare = Some(out.len() - 1);
            continue;
        }
        if let Some(rest) = line.strip_prefix("l.")
            && let Some(index) = bare
            && let Ok(number) = rest
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
            && out[index].line.is_none()
        {
            // TeX prints `! message` and then the offending line as `l.42 ...`.
            out[index].line = Some(number);
            bare = None;
        }
        if out.len() >= 50 {
            break;
        }
    }
    out
}

/// `main.tex:12: message`, the shape `-file-line-error` produces and tectonic
/// echoes.
fn file_line(line: &str) -> Option<(String, u32, &str)> {
    let mut parts = line.splitn(3, ':');
    let path = parts.next()?.trim();
    let number = parts.next()?.trim().parse::<u32>().ok()?;
    let message = parts.next()?.trim();
    if path.contains(' ') || !is_source(Path::new(path)) {
        return None;
    }
    let path = path.strip_prefix("./").unwrap_or(path);
    Some((path.to_string(), number, message))
}

fn severity_of(message: &str) -> &'static str {
    if message.to_lowercase().contains("warning") {
        "warning"
    } else {
        "error"
    }
}

fn tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    text.chars().skip(count - max).collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_latex_sources_are_editable() {
        let root = Path::new("/tmp/paper");
        assert!(source_path(root, "main.tex").is_some());
        assert!(source_path(root, "refs.bib").is_some());
        assert!(source_path(root, "sections/intro.tex").is_some());
        assert!(source_path(root, "outputs/main.tex").is_none());
        assert!(source_path(root, ".hidden.tex").is_none());
        assert!(source_path(root, "../escape.tex").is_none());
        assert!(source_path(root, "run.py").is_none());
        assert!(source_path(root, "").is_none());
    }

    #[test]
    fn list_puts_main_first_and_skips_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("outputs")).unwrap();
        fs::write(root.join("main.tex"), "\\documentclass{article}").unwrap();
        fs::write(root.join("refs.bib"), "@misc{x}").unwrap();
        fs::write(root.join("notes.md"), "not a source").unwrap();
        fs::write(root.join("outputs/main.tex"), "generated").unwrap();

        let files = sources(root);
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, vec!["main.tex", "refs.bib"]);

        let stamps = stamps(root);
        assert_eq!(stamps.len(), 2);
        assert!(stamps.contains_key("main.tex"));
    }

    #[test]
    fn a_write_needs_the_version_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("main.tex"), "one").unwrap();
        let first = read(root, "main.tex").unwrap();

        let saved = match write(root, "main.tex", "two", Some(&first.hash)).unwrap() {
            Written::Saved(saved) => saved,
            Written::Conflict(_) => panic!("a fresh hash should write"),
        };
        assert_eq!(fs::read_to_string(root.join("main.tex")).unwrap(), "two");
        assert_ne!(saved.hash, first.hash);

        // The agent edited the file meanwhile: the stale buffer must not win.
        fs::write(root.join("main.tex"), "agent").unwrap();
        let conflict = write(root, "main.tex", "two", Some(&first.hash)).unwrap();
        match conflict {
            Written::Conflict(disk) => assert_eq!(disk.text, "agent"),
            Written::Saved(_) => panic!("a stale hash must not overwrite"),
        }
        assert_eq!(fs::read_to_string(root.join("main.tex")).unwrap(), "agent");

        // Creating over an existing file is a conflict too; creating a new one is not.
        assert!(matches!(
            write(root, "main.tex", "x", None).unwrap(),
            Written::Conflict(_)
        ));
        assert!(matches!(
            write(root, "sections/intro.tex", "new", None).unwrap(),
            Written::Saved(_)
        ));
        assert!(write(root, "outputs/x.tex", "no", None).is_err());
    }

    #[test]
    fn writes_leave_no_temp_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "main.tex", "text", None).unwrap();
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["main.tex"]);
    }

    #[test]
    fn diagnostics_come_back_with_a_file_and_a_line() {
        let log = "\
This is pdfTeX
./main.tex:12: Undefined control sequence.
main.tex:19: LaTeX Warning: Reference `fig' undefined.
! Missing $ inserted.
l.42 \\bad
LaTeX Warning: Label(s) may have changed.
";
        let found = diagnostics(log);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].path.as_deref(), Some("main.tex"));
        assert_eq!(found[0].line, Some(12));
        assert_eq!(found[0].severity, "error");
        assert_eq!(found[1].severity, "warning");
        assert_eq!(found[2].line, Some(42));
        assert_eq!(found[2].message, "Missing $ inserted.");
        assert_eq!(found[2].path, None);
    }

    #[test]
    fn tectonic_prefixed_errors_keep_their_position() {
        let found = diagnostics("error: main.tex:7: Environment tikzpicture undefined.\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path.as_deref(), Some("main.tex"));
        assert_eq!(found[0].line, Some(7));
        assert_eq!(found[0].severity, "error");
    }

    #[test]
    fn the_main_document_is_found_by_name_then_by_depth() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sections")).unwrap();
        fs::write(root.join("sections/intro.tex"), "x").unwrap();
        assert_eq!(main_tex(root).as_deref(), Some("sections/intro.tex"));
        fs::write(root.join("paper.tex"), "x").unwrap();
        assert_eq!(main_tex(root).as_deref(), Some("paper.tex"));
        fs::write(root.join("main.tex"), "x").unwrap();
        assert_eq!(main_tex(root).as_deref(), Some("main.tex"));
    }

    #[test]
    fn logs_are_capped_from_the_front() {
        let long = format!("{}{}", "x".repeat(20), "tail");
        assert_eq!(tail(&long, 4), "tail");
        assert_eq!(tail(&long, 100), long);
    }
}
