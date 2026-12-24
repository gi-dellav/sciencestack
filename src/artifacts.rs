//! The artifact shelf: what the agent produced under `.artifacts/<name>/`, and
//! the Regenerate button that re-runs `<name>/run.py` from scratch.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::Project;

/// A re-run is a script, not a task: it gets five minutes.
const REGENERATE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_FILES: usize = 300;
const MAX_DEPTH: usize = 4;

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
                    Some(scan(&entry.path(), name))
                })
                .collect()
        })
        .unwrap_or_default();
    artifacts.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
    artifacts
}

fn scan(dir: &Path, name: String) -> Artifact {
    let script = dir.join("run.py");
    let mut updated = mtime(&script);
    let mut outputs = Vec::new();
    collect(&dir.join("outputs"), "", 0, &mut outputs, &mut updated);
    Artifact {
        name,
        has_script: script.is_file(),
        tex: has_tex(dir),
        outputs,
        updated,
    }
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

/// Re-run an artifact's script from the project root.
pub async fn regenerate(project: Arc<Project>, name: String) -> Result<RegenerateOutput> {
    let dir = project.artifacts.join(&name);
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
}
