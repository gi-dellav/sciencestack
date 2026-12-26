//! The artifact shelf: what the agent produced under `.artifacts/<name>/`, and
//! the Regenerate button that re-runs `<name>/run.py` from scratch.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::Project;

/// A re-run is a script, not a task: it gets five minutes.
const REGENERATE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_FILES: usize = 300;
const MAX_DEPTH: usize = 4;
/// The manifest that sits next to `run.py`.
pub const MANIFEST: &str = "artifact.json";

#[derive(Debug, Serialize)]
pub struct Artifact {
    pub name: String,
    pub has_script: bool,
    /// True when the artifact holds a `.tex` source the editor can open and
    /// compile.
    pub tex: bool,
    pub outputs: Vec<OutputFile>,
    /// Newest mtime among the script and its outputs, so the shelf can sort.
    pub updated: u64,
    /// Artifacts its manifest declares it reads from.
    pub depends_on: Vec<String>,
}

/// `.artifacts/<name>/artifact.json`: prose for the report, and the inputs
/// that turn another artifact into a dependency Regenerate rebuilds first.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub description: String,
    /// Paths this artifact reads, relative to the artifact's own directory.
    #[serde(default)]
    pub inputs: Vec<String>,
}

pub fn manifest(dir: &Path) -> Manifest {
    fs::read_to_string(dir.join(MANIFEST))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

#[derive(Debug, Serialize)]
pub struct OutputFile {
    /// Path inside `outputs/`, with `/` separators.
    pub path: String,
    pub size: u64,
    pub kind: Kind,
}

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    Html,
    Pdf,
    Text,
    Other,
}

#[derive(Debug, Serialize)]
pub struct RegenerateOutput {
    pub ok: bool,
    pub code: Option<i32>,
    pub log: String,
}

/// Every artifact directory under `root`, newest first.
pub fn list(root: &Path) -> Vec<Artifact> {
    let mut artifacts: Vec<Artifact> = fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') {
                        return None;
                    }
                    Some(scan(root, &entry.path(), name))
                })
                .collect()
        })
        .unwrap_or_default();
    artifacts.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
    artifacts
}

fn scan(root: &Path, dir: &Path, name: String) -> Artifact {
    let script = dir.join("run.py");
    let mut updated = mtime(&script);
    let mut outputs = Vec::new();
    collect(&dir.join("outputs"), "", 0, &mut outputs, &mut updated);
    let depends_on = depends_on(root, dir);
    Artifact {
        name,
        has_script: script.is_file(),
        tex: has_tex(dir),
        outputs,
        updated,
        depends_on,
    }
}

/// The artifacts `dir`'s manifest says it reads from: any input that resolves
/// inside another artifact under `root`.
pub fn depends_on(root: &Path, dir: &Path) -> Vec<String> {
    let own = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let mut names: Vec<String> = manifest(dir)
        .inputs
        .iter()
        .filter_map(|input| dependency(root, dir, input))
        .filter(|name| Some(name) != own.as_ref() && valid_name(name))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn dependency(root: &Path, dir: &Path, input: &str) -> Option<String> {
    let resolved = normalize(&dir.join(input))?;
    let rest = resolved.strip_prefix(root).ok()?;
    let mut parts = rest.components();
    match parts.next()? {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    }
}

/// Resolve `.` and `..` without touching the disk; `None` when the path climbs
/// past its root.
fn normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// Whether the artifact has a `.tex` source the LaTeX editor can open: the
/// shelf only needs the flag, so it does not walk the tree for it.
fn has_tex(dir: &Path) -> bool {
    let mut pending = vec![dir.to_path_buf()];
    for _ in 0..MAX_DEPTH {
        let mut next = Vec::new();
        for current in pending {
            let Ok(entries) = fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name == "outputs") {
                        continue;
                    }
                    next.push(path);
                } else if path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("tex"))
                {
                    return true;
                }
            }
        }
        pending = next;
    }
    false
}

fn collect(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<OutputFile>, updated: &mut u64) {
    if depth > MAX_DEPTH {
        return;
    }
    let mut paths: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        Err(_) => return,
    };
    paths.sort();
    for path in paths {
        if out.len() >= MAX_FILES {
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
            name
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            collect(&path, &relative, depth + 1, out, updated);
            continue;
        }
        *updated = (*updated).max(mtime(&path));
        out.push(OutputFile {
            kind: kind_of(&path),
            path: relative,
            size: fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0),
        });
    }
}

fn mtime(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn kind_of(path: &Path) -> Kind {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" => Kind::Image,
        "html" | "htm" => Kind::Html,
        "pdf" => Kind::Pdf,
        "txt" | "md" | "csv" | "tsv" | "json" | "yaml" | "yml" | "log" | "out" | "err" | "xml" => {
            Kind::Text
        }
        _ => Kind::Other,
    }
}

pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "html" | "htm" => "text/html; charset=utf-8",
        "pdf" => "application/pdf",
        "csv" | "tsv" | "txt" | "log" | "out" | "err" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// An artifact name must be a single path component we generated nothing for:
/// no separators, no traversal, nothing hidden.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
}

/// Join `relative` under `root`, refusing anything that could escape it.
pub fn safe_join(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    if path.is_absolute() || relative.is_empty() {
        return None;
    }
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(root.join(path))
}

/// The artifacts a Regenerate of `name` has to run, dependencies first and
/// `name` last. Refuses a cycle or an artifact that is not there.
pub fn plan(root: &Path, name: &str) -> Result<Vec<String>> {
    let mut order = Vec::new();
    visit(root, name, &mut Vec::new(), &mut order)?;
    Ok(order)
}

fn visit(root: &Path, name: &str, stack: &mut Vec<String>, order: &mut Vec<String>) -> Result<()> {
    if order.iter().any(|done| done == name) {
        return Ok(());
    }
    if let Some(at) = stack.iter().position(|seen| seen == name) {
        let mut cycle = stack[at..].to_vec();
        cycle.push(name.to_string());
        bail!("artifact dependency cycle: {}", cycle.join(" -> "));
    }
    let dir = root.join(name);
    if !dir.is_dir() {
        bail!("no artifact {name:?}");
    }
    stack.push(name.to_string());
    for dep in depends_on(root, &dir) {
        visit(root, &dep, stack, order)?;
    }
    stack.pop();
    order.push(name.to_string());
    Ok(())
}

/// True when an artifact has to be rebuilt: its script or manifest is newer
/// than its outputs, or it has none. An artifact without a script is never run.
fn needs_run(dir: &Path) -> bool {
    let script = dir.join("run.py");
    if !script.is_file() {
        return false;
    }
    let source = mtime(&script).max(mtime(&dir.join(MANIFEST)));
    let mut outputs = Vec::new();
    let mut newest = 0;
    collect(&dir.join("outputs"), "", 0, &mut outputs, &mut newest);
    outputs.is_empty() || newest < source
}

/// What the shelf looked like at one moment: name → (mtime, file count, bytes).
pub type Snapshot = BTreeMap<String, (u64, usize, u64)>;

pub fn snapshot(root: &Path) -> Snapshot {
    list(root)
        .into_iter()
        .map(|artifact| {
            let bytes = artifact.outputs.iter().map(|output| output.size).sum();
            (
                artifact.name,
                (artifact.updated, artifact.outputs.len(), bytes),
            )
        })
        .collect()
}

/// Artifacts a run created or rewrote, in name order.
pub fn changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    after
        .iter()
        .filter(|(name, signature)| before.get(*name) != Some(signature))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Re-run an artifact's script from the project root, after every declared
/// dependency whose outputs are missing or older than its own sources.
pub async fn regenerate(project: Arc<Project>, name: String) -> Result<RegenerateOutput> {
    let order = plan(&project.artifacts, &name)?;
    let last = order.len() - 1;
    let mut steps: Vec<(String, RegenerateOutput)> = Vec::new();
    for (index, item) in order.iter().enumerate() {
        let dir = project.artifacts.join(item);
        if index < last && !needs_run(&dir) {
            continue;
        }
        let output = run_script(&project, &dir, item).await?;
        let ok = output.ok;
        steps.push((item.clone(), output));
        if !ok {
            break;
        }
    }
    let ok = steps.last().is_some_and(|(_, output)| output.ok);
    let code = steps.last().and_then(|(_, output)| output.code);
    let log = match steps.len() {
        1 => steps.remove(0).1.log,
        _ => steps
            .into_iter()
            .map(|(item, output)| format!("== {item} ==\n{}\n", output.log))
            .collect(),
    };
    Ok(RegenerateOutput { ok, code, log })
}

async fn run_script(project: &Project, dir: &Path, name: &str) -> Result<RegenerateOutput> {
    let script = dir.join("run.py");
    if !script.is_file() {
        bail!("no run.py in artifact {name:?}");
    }

    let child = tokio::process::Command::new(&project.python)
        .arg(&script)
        .current_dir(&project.root)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();

    let output = tokio::time::timeout(REGENERATE_TIMEOUT, child)
        .await
        .with_context(|| format!("{} timed out", project.python))?
        .with_context(|| format!("running {}", project.python))?;

    let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.trim().is_empty() {
        if !log.is_empty() && !log.ends_with('\n') {
            log.push('\n');
        }
        log.push_str(&stderr);
    }

    Ok(RegenerateOutput {
        ok: output.status.success(),
        code: output.status.code(),
        log,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_names_cannot_traverse() {
        assert!(valid_name("umap-clusters"));
        assert!(!valid_name(""));
        assert!(!valid_name(".."));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name("a\\b"));
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let root = Path::new("/tmp/out");
        assert_eq!(
            safe_join(root, "figures/plot.png"),
            Some(PathBuf::from("/tmp/out/figures/plot.png"))
        );
        assert!(safe_join(root, "../secrets").is_none());
        assert!(safe_join(root, "/etc/passwd").is_none());
        assert!(safe_join(root, "").is_none());
    }

    #[test]
    fn list_finds_scripts_and_outputs_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("umap/outputs/figures")).unwrap();
        fs::write(root.join("umap/run.py"), "print('hi')").unwrap();
        fs::write(root.join("umap/outputs/figures/plot.png"), b"png").unwrap();
        fs::write(root.join("umap/outputs/table.csv"), "a,b\n").unwrap();
        fs::create_dir_all(root.join("empty/outputs")).unwrap();

        let artifacts = list(root);
        assert_eq!(artifacts.len(), 2);
        let umap = artifacts.iter().find(|a| a.name == "umap").unwrap();
        assert!(umap.has_script);
        let paths: Vec<&str> = umap.outputs.iter().map(|o| o.path.as_str()).collect();
        assert_eq!(paths, vec!["figures/plot.png", "table.csv"]);
        assert_eq!(umap.outputs[0].kind, Kind::Image);
        assert_eq!(umap.outputs[1].kind, Kind::Text);

        let empty = artifacts.iter().find(|a| a.name == "empty").unwrap();
        assert!(!empty.has_script);
        assert!(empty.outputs.is_empty());
    }

    #[test]
    fn a_tex_artifact_is_flagged_for_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("paper/outputs")).unwrap();
        fs::write(root.join("paper/main.tex"), "x").unwrap();
        fs::create_dir_all(root.join("plot/outputs")).unwrap();
        // A generated `.tex` under `outputs/` is not a source the editor edits.
        fs::write(root.join("plot/outputs/generated.tex"), "x").unwrap();

        let artifacts = list(root);
        assert!(artifacts.iter().find(|a| a.name == "paper").unwrap().tex);
        assert!(!artifacts.iter().find(|a| a.name == "plot").unwrap().tex);
    }

    #[test]
    fn content_types_cover_the_shelf() {
        assert_eq!(content_type(Path::new("a/b.png")), "image/png");
        assert_eq!(
            content_type(Path::new("x.csv")),
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            content_type(Path::new("y.HTML")),
            "text/html; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("z.bin")), "application/octet-stream");
    }

    #[test]
    fn manifests_declare_what_an_artifact_reads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["raw", "plot", "paper"] {
            fs::create_dir_all(root.join(name).join("outputs")).unwrap();
            fs::write(root.join(name).join("run.py"), "x").unwrap();
        }
        fs::write(
            root.join("plot/artifact.json"),
            r#"{"description": "a plot", "inputs": ["../raw/outputs/table.csv", "../../data/raw.csv"]}"#,
        )
        .unwrap();
        // Reading itself, or climbing out of the artifacts root, is not a
        // dependency.
        fs::write(
            root.join("paper/artifact.json"),
            r#"{"inputs": ["../paper/outputs/a.tex", "../../outside.csv"]}"#,
        )
        .unwrap();

        let artifacts = list(root);
        let plot = artifacts.iter().find(|a| a.name == "plot").unwrap();
        assert_eq!(plot.depends_on, vec!["raw".to_string()]);
        let paper = artifacts.iter().find(|a| a.name == "paper").unwrap();
        assert!(paper.depends_on.is_empty());
        assert_eq!(manifest(&root.join("plot")).description, "a plot");
        assert!(manifest(&root.join("raw")).inputs.is_empty());
    }

    #[test]
    fn the_plan_runs_dependencies_first_and_refuses_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["raw", "plot", "paper"] {
            fs::create_dir_all(root.join(name).join("outputs")).unwrap();
            fs::write(root.join(name).join("run.py"), "x").unwrap();
        }
        fs::write(
            root.join("plot/artifact.json"),
            r#"{"inputs": ["../raw/outputs/table.csv"]}"#,
        )
        .unwrap();
        fs::write(
            root.join("paper/artifact.json"),
            r#"{"inputs": ["../plot/outputs/fig.png"]}"#,
        )
        .unwrap();
        assert_eq!(plan(root, "paper").unwrap(), vec!["raw", "plot", "paper"]);
        assert!(plan(root, "nope").is_err());

        fs::write(
            root.join("raw/artifact.json"),
            r#"{"inputs": ["../paper/outputs/main.pdf"]}"#,
        )
        .unwrap();
        let error = plan(root, "paper").unwrap_err().to_string();
        assert!(error.contains("cycle"), "{error}");
    }

    #[test]
    fn only_stale_artifacts_need_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("fresh");
        fs::create_dir_all(root.join("outputs")).unwrap();
        fs::write(root.join("run.py"), "x").unwrap();
        fs::write(root.join("outputs/table.csv"), "a,b\n").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(500);
        std::fs::File::options()
            .write(true)
            .open(root.join("run.py"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(!needs_run(&root), "outputs newer than the script");

        fs::remove_file(root.join("outputs/table.csv")).unwrap();
        assert!(needs_run(&root), "no outputs at all");

        fs::write(root.join("outputs/table.csv"), "a,b\n").unwrap();
        fs::write(root.join(MANIFEST), r#"{"inputs": []}"#).unwrap();
        std::fs::File::options()
            .write(true)
            .open(root.join("run.py"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(500))
            .unwrap();
        assert!(needs_run(&root), "script newer than the outputs");

        fs::remove_file(root.join("run.py")).unwrap();
        assert!(!needs_run(&root), "nothing to run");
    }

    #[test]
    fn a_snapshot_tells_which_artifacts_a_run_changed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("plot/outputs")).unwrap();
        fs::write(root.join("plot/run.py"), "x").unwrap();
        fs::write(root.join("plot/outputs/fig.png"), b"one").unwrap();
        let before = snapshot(root);

        fs::create_dir_all(root.join("table/outputs")).unwrap();
        fs::write(root.join("table/outputs/t.csv"), "a\n").unwrap();
        fs::write(root.join("plot/outputs/fig.png"), b"a longer figure").unwrap();
        let after = snapshot(root);
        assert_eq!(changed(&before, &after), vec!["plot", "table"]);
        assert!(changed(&before, &before).is_empty());
    }

    #[tokio::test]
    async fn regenerate_rebuilds_declared_dependencies_first() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("order.log");
        for name in ["raw", "plot"] {
            let dir = root.path().join(".artifacts").join(name);
            fs::create_dir_all(dir.join("outputs")).unwrap();
            // `python` is /bin/sh here, so `run.py` is a shell script.
            let script = if name == "raw" {
                format!(
                    "echo raw >> {}\nmkdir -p .artifacts/raw/outputs\necho x > .artifacts/raw/outputs/table.csv\n",
                    log.display()
                )
            } else {
                format!("echo plot >> {}\n", log.display())
            };
            fs::write(dir.join("run.py"), script).unwrap();
        }
        fs::write(
            root.path().join(".artifacts/plot/artifact.json"),
            r#"{"inputs": ["../raw/outputs/table.csv"]}"#,
        )
        .unwrap();

        let app = crate::App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "/bin/sh".into(),
            None,
            state.path(),
        );
        let project = app.add(root.path(), None).unwrap();

        let first = regenerate(project.clone(), "plot".into()).await.unwrap();
        assert!(first.ok, "{}", first.log);
        assert!(first.log.contains("== raw =="));
        assert_eq!(fs::read_to_string(&log).unwrap(), "raw\nplot\n");

        // The dependency's outputs are now newer than its script, so the next
        // regenerate leaves it alone.
        let second = regenerate(project, "plot".into()).await.unwrap();
        assert!(second.ok, "{}", second.log);
        assert!(!second.log.contains("raw"));
        assert_eq!(fs::read_to_string(&log).unwrap(), "raw\nplot\nplot\n");
    }
}
