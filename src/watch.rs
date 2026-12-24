//! A tiny polling file watcher over the artifacts' LaTeX sources: the agent
//! writes files while the scientist edits them, so the editor needs to hear
//! about a changed version even when it is not the one typing.
//!
//! Polling rather than an OS notify hook: the tree is a handful of files, the
//! UI already polls, and this needs no dependency.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

use crate::{App, latex};

const INTERVAL: Duration = Duration::from_millis(800);

/// How often a project's sources changed, and when that last happened.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Rev {
    pub rev: u64,
    /// Unix milliseconds of the last change; zero if nothing ever changed.
    pub changed_at: u64,
}

#[derive(Default)]
struct State {
    revs: BTreeMap<String, Rev>,
    stamps: BTreeMap<String, BTreeMap<String, (u64, u64)>>,
}

/// The watcher's memory: the last stamps it saw per project, so it can tell a
/// change from a poll that saw nothing new.
#[derive(Default)]
pub struct Watcher {
    state: Mutex<State>,
}

impl Watcher {
    pub fn new() -> Watcher {
        Watcher::default()
    }

    pub fn rev(&self, project: &str) -> Rev {
        self.state
            .lock()
            .unwrap()
            .revs
            .get(project)
            .copied()
            .unwrap_or_default()
    }

    /// Compare one project's sources against the last look and bump its
    /// revision when anything moved.
    pub fn scan(&self, project: &str, artifacts: &Path) {
        let current = stamps(artifacts);
        let mut state = self.state.lock().unwrap();
        if state.stamps.get(project) == Some(&current) {
            return;
        }
        let rev = state.revs.get(project).map(|rev| rev.rev).unwrap_or(0) + 1;
        state.revs.insert(
            project.to_string(),
            Rev {
                rev,
                changed_at: now_ms(),
            },
        );
        state.stamps.insert(project.to_string(), current);
    }
}

/// One stamp map for the whole artifacts tree: (path, mtime, size) keyed by
/// `<artifact>/<source>`.
fn stamps(artifacts: &Path) -> BTreeMap<String, (u64, u64)> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(artifacts) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        for (relative, stamp) in latex::stamps(&path) {
            out.insert(format!("{name}/{relative}"), stamp);
        }
    }
    out
}

/// Watch every project, forever. Spawned once with the server.
pub async fn run(app: Arc<App>) {
    loop {
        tokio::time::sleep(INTERVAL).await;
        for project in app.projects() {
            app.watch.scan(&project.id, &project.artifacts);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_changed_source_bumps_the_revision() {
        let dir = tempfile::tempdir().unwrap();
        let artifacts = dir.path();
        fs::create_dir_all(artifacts.join("paper")).unwrap();
        fs::write(artifacts.join("paper/main.tex"), "one").unwrap();

        let watcher = Watcher::new();
        watcher.scan("p", artifacts);
        let first = watcher.rev("p");
        assert_eq!(first.rev, 1);

        // Nothing changed: the revision holds still, so pollers do not refetch.
        watcher.scan("p", artifacts);
        assert_eq!(watcher.rev("p").rev, 1);

        fs::write(artifacts.join("paper/main.tex"), "second revision").unwrap();
        watcher.scan("p", artifacts);
        let third = watcher.rev("p");
        assert_eq!(third.rev, 2);
        assert!(third.changed_at >= first.changed_at);

        // A new file counts too.
        fs::write(artifacts.join("paper/refs.bib"), "@misc{x}").unwrap();
        watcher.scan("p", artifacts);
        assert_eq!(watcher.rev("p").rev, 3);
    }

    #[test]
    fn an_unknown_project_has_a_zero_revision() {
        let watcher = Watcher::new();
        let rev = watcher.rev("nope");
        assert_eq!(rev.rev, 0);
        assert_eq!(rev.changed_at, 0);
    }
}
