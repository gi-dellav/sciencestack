//! The floating explorer's half of the daemon: the project tree, the text of
//! one file, and its versioned save.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::artifacts::safe_join;

/// Editing anything larger in a textarea is already unreasonable.
const MAX_FILE_BYTES: u64 = 2 << 20;
/// The tree is rendered fully open, so it has to stay small enough to read.
const MAX_ENTRIES: usize = 2000;
const MAX_DEPTH: usize = 6;
/// Directories an editor never needs to walk.
const SKIP: [&str; 8] = [
    ".git",
    "node_modules",
    "__pycache__",
    ".venv",
    "target",
    "dist",
    ".mypy_cache",
    ".pytest_cache",
];

#[derive(Debug, Serialize)]
pub struct Entry {
    /// Path relative to the project root, with `/` separators.
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// A file's text plus the version it is: `hash` is what a save quotes back, so
/// a stale buffer cannot silently overwrite the agent's edit.
#[derive(Debug, Serialize)]
pub struct FileText {
    pub path: String,
    pub mtime: u64,
    pub hash: String,
    pub text: String,
}

/// The outcome of a save: either the new version, or the one on disk that won.
pub enum Written {
    Saved(FileText),
    Conflict(FileText),
}

/// Everything under the project root, parents before children, directories
/// first. Hidden entries are listed: `.artifacts/` is the point of the project.
pub fn tree(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    walk(root, "", 0, &mut out);
    out
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<Entry>) {
    if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(PathBuf, String, bool)> = entries
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            // A symlink could point outside the project or loop forever.
            if kind.is_symlink() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if SKIP.contains(&name.as_str()) {
                return None;
            }
            Some((entry.path(), name, kind.is_dir()))
        })
        .collect();
    items.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    for (path, name, is_dir) in items {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        out.push(Entry {
            size: if is_dir { 0 } else { size_of(&path) },
            path: relative.clone(),
            name,
            dir: is_dir,
        });
        if is_dir {
            walk(&path, &relative, depth + 1, out);
        }
    }
}

pub fn read(root: &Path, relative: &str) -> Result<FileText> {
    let target = safe_join(root, relative).context("bad path")?;
    let meta = fs::metadata(&target).with_context(|| format!("reading {relative}"))?;
    if !meta.is_file() {
        bail!("{relative} is not a file");
    }
    if meta.len() > MAX_FILE_BYTES {
        bail!("{relative} is too large to edit");
    }
    let bytes = fs::read(&target).with_context(|| format!("reading {relative}"))?;
    let text =
        String::from_utf8(bytes.clone()).with_context(|| format!("{relative} is not text"))?;
    Ok(FileText {
        path: relative.to_string(),
        mtime: mtime_ms(&target),
        hash: hash_of(&bytes),
        text,
    })
}

/// Save a file, refusing to clobber a version the caller never saw.
///
/// `if_match` is the hash the buffer was based on; `"*"` or `None` means the
/// file is new, so anything already on disk is a conflict.
pub fn write(root: &Path, relative: &str, text: &str, if_match: Option<&str>) -> Result<Written> {
    let target = safe_join(root, relative).context("bad path")?;
    if text.len() as u64 > MAX_FILE_BYTES {
        bail!("{relative} is too large to edit");
    }
    let creating = matches!(if_match, None | Some("*"));
    match fs::read(&target) {
        Ok(bytes) if creating => return Ok(Written::Conflict(disk(relative, &target, &bytes))),
        Ok(bytes) if Some(hash_of(&bytes)) != if_match.map(str::to_string) => {
            return Ok(Written::Conflict(disk(relative, &target, &bytes)));
        }
        Ok(_) => {}
        Err(_) if creating => {}
        Err(_) => bail!("{relative} is no longer on disk"),
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    // Write beside the file under a name the tree skips, then rename, so a
    // poll never sees half a file.
    let temp = target.with_file_name(format!(
        ".{}.tmp",
        target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    fs::write(&temp, text).with_context(|| format!("writing {relative}"))?;
    fs::rename(&temp, &target).with_context(|| format!("writing {relative}"))?;
    Ok(Written::Saved(FileText {
        path: relative.to_string(),
        mtime: mtime_ms(&target),
        hash: hash_of(text.as_bytes()),
        text: text.to_string(),
    }))
}

fn disk(relative: &str, target: &Path, bytes: &[u8]) -> FileText {
    FileText {
        path: relative.to_string(),
        mtime: mtime_ms(target),
        hash: hash_of(bytes),
        text: String::from_utf8_lossy(bytes).into_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_lists_dirs_first_and_skips_vendor_noise() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("AGENTS.md"), "x").unwrap();
        fs::create_dir_all(root.join(".artifacts/plot")).unwrap();
        fs::write(root.join(".artifacts/plot/run.py"), "print(1)").unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(root.join("node_modules/pkg/index.js"), "x").unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/config"), "x").unwrap();

        let entries = tree(root);
        let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".artifacts",
                ".artifacts/plot",
                ".artifacts/plot/run.py",
                "AGENTS.md"
            ]
        );
        let plot = entries
            .iter()
            .find(|e| e.path == ".artifacts/plot")
            .unwrap();
        assert!(plot.dir);
        let script = entries
            .iter()
            .find(|e| e.path == ".artifacts/plot/run.py")
            .unwrap();
        assert!(!script.dir);
        assert_eq!(script.size, "print(1)".len() as u64);
    }

    #[test]
    fn reads_are_text_only_and_stay_inside_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("notes.md"), "hello").unwrap();
        fs::write(root.join("blob.bin"), [0, 159, 146, 150]).unwrap();

        assert_eq!(read(root, "notes.md").unwrap().text, "hello");
        assert!(read(root, "../escape").is_err());
        assert!(read(root, "/etc/passwd").is_err());
        assert!(read(root, "").is_err());
        assert!(read(root, "missing.md").is_err());
        assert!(
            read(root, "blob.bin").is_err(),
            "binary bytes are not editable"
        );
        fs::create_dir_all(root.join("sub")).unwrap();
        assert!(read(root, "sub").is_err(), "a directory is not a file");
    }

    #[test]
    fn a_save_needs_the_version_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("run.py"), "one").unwrap();
        let first = read(root, "run.py").unwrap();

        let saved = match write(root, "run.py", "two", Some(&first.hash)).unwrap() {
            Written::Saved(saved) => saved,
            Written::Conflict(_) => panic!("a fresh hash should write"),
        };
        assert_eq!(fs::read_to_string(root.join("run.py")).unwrap(), "two");
        assert_ne!(saved.hash, first.hash);

        // The agent edited the file meanwhile: the stale buffer must not win.
        fs::write(root.join("run.py"), "agent").unwrap();
        match write(root, "run.py", "two", Some(&first.hash)).unwrap() {
            Written::Conflict(disk) => assert_eq!(disk.text, "agent"),
            Written::Saved(_) => panic!("a stale hash must not overwrite"),
        }
        assert_eq!(fs::read_to_string(root.join("run.py")).unwrap(), "agent");

        // Creating over an existing file is a conflict too; a new one is not.
        assert!(matches!(
            write(root, "run.py", "x", None).unwrap(),
            Written::Conflict(_)
        ));
        assert!(matches!(
            write(root, "sub/notes.md", "new", None).unwrap(),
            Written::Saved(_)
        ));
        assert!(write(root, "../escape.md", "no", None).is_err());
    }

    #[test]
    fn saves_leave_no_temp_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "run.py", "text", None).unwrap();
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["run.py"]);
    }
}
