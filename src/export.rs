//! Export: a zip bundle of the artifacts with their provenance, and a
//! standalone HTML report that reads on its own with the figures inlined.

use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::artifacts::{self, Kind, Manifest};
use crate::turns::Turn;
use crate::{Project, now_secs};

/// Largest output inlined into the report as a data URI.
const MAX_INLINE: u64 = 8 << 20;
/// Largest text output inlined into the report.
const MAX_TEXT: usize = 200_000;

/// Everything the shelf holds plus the run history, as one zip archive.
pub fn bundle(project: &Project) -> Result<Vec<u8>> {
    let list = artifacts::list(&project.artifacts);
    let turns = project.inner.lock().unwrap().turns.clone();
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        (
            "README.md".into(),
            readme(project, &list, &turns).into_bytes(),
        ),
        (
            "provenance.json".into(),
            serde_json::to_vec_pretty(&Provenance {
                project: project.root.display().to_string(),
                exported_at: now_secs(),
                artifacts: &list,
                turns: &turns,
            })?,
        ),
    ];
    for artifact in &list {
        let dir = project.artifacts.join(&artifact.name);
        let mut files = Vec::new();
        walk(&dir, &artifact.name, &mut files);
        for (relative, path) in files {
            if let Ok(bytes) = fs::read(&path) {
                entries.push((format!("artifacts/{relative}"), bytes));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(zip(&entries))
}

/// Every file under `dir`, as (path relative to the artifacts root, absolute).
fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let relative = format!("{prefix}/{name}");
        if path.is_dir() {
            walk(&path, &relative, out);
        } else {
            out.push((relative, path));
        }
    }
}

fn readme(project: &Project, list: &[artifacts::Artifact], turns: &[Turn]) -> String {
    let mut text = format!(
        "# {} — sciencestack bundle\n\n\
         Exported {} · {} artifacts · {} runs.\n\n\
         `artifacts/<name>/` is the artifact directory as the project kept it: \
         `run.py` is the generator, `outputs/` what it produced, `artifact.json` \
         the manifest. `provenance.json` lists every run with the prompt that \
         started it and the artifacts it rewrote.\n\n\
         Re-run one from the project root with `python3 .artifacts/<name>/run.py`.\n",
        project_name(project),
        stamp(now_secs()),
        list.len(),
        turns.len()
    );
    for artifact in list {
        let manifest = artifacts::manifest(&project.artifacts.join(&artifact.name));
        text.push_str(&format!("\n## {}\n", artifact.name));
        if !manifest.description.is_empty() {
            text.push_str(&format!("\n{}\n", manifest.description));
        }
        if !artifact.depends_on.is_empty() {
            text.push_str(&format!("\nReads: {}\n", artifact.depends_on.join(", ")));
        }
        if let Some(turn) = producer(turns, &artifact.name) {
            text.push_str(&format!("\nProduced by run #{}: {}\n", turn.n, turn.prompt));
        }
    }
    text
}

#[derive(Serialize)]
struct Provenance<'a> {
    project: String,
    exported_at: u64,
    artifacts: &'a [artifacts::Artifact],
    turns: &'a [Turn],
}

/// The newest run that touched `name`.
fn producer<'a>(turns: &'a [Turn], name: &str) -> Option<&'a Turn> {
    turns
        .iter()
        .find(|turn| turn.artifacts.iter().any(|artifact| artifact == name))
}

fn project_name(project: &Project) -> String {
    project
        .root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| project.root.display().to_string())
}

/// A standalone HTML report: every artifact with its description, the run that
/// produced it, and its outputs inlined where they can be read in a browser.
pub fn report(project: &Project) -> Result<String> {
    let list = artifacts::list(&project.artifacts);
    let turns = project.inner.lock().unwrap().turns.clone();
    let mut html = String::new();
    html.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str(&format!(
        "<title>{} — sciencestack report</title>\n<style>{STYLE}</style>\n</head>\n<body>\n",
        esc(&project_name(project))
    ));
    html.push_str(&format!(
        "<header><h1>{}</h1><p class=\"meta\">{} artifacts · {} runs · generated {}</p></header>\n<main>\n",
        esc(&project_name(project)),
        list.len(),
        turns.len(),
        stamp(now_secs())
    ));

    for artifact in &list {
        let dir = project.artifacts.join(&artifact.name);
        let manifest: Manifest = artifacts::manifest(&dir);
        html.push_str("<article>\n");
        html.push_str(&format!("<h2>{}</h2>\n", esc(&artifact.name)));
        if !manifest.description.is_empty() {
            html.push_str(&format!(
                "<p class=\"meta\">{}</p>\n",
                esc(&manifest.description)
            ));
        }
        if !artifact.depends_on.is_empty() {
            html.push_str(&format!(
                "<p class=\"meta\">reads: {}</p>\n",
                esc(&artifact.depends_on.join(", "))
            ));
        }
        match producer(&turns, &artifact.name) {
            Some(turn) => html.push_str(&format!(
                "<p class=\"meta\">run #{} · {} · <span class=\"prompt\">{}</span></p>\n",
                turn.n,
                stamp(turn.finished),
                esc(&turn.prompt)
            )),
            None => html.push_str("<p class=\"meta\">no run recorded</p>\n"),
        }
        for output in &artifact.outputs {
            let Some(path) = artifacts::safe_join(&dir.join("outputs"), &output.path) else {
                continue;
            };
            html.push_str(&inline(&path, output.kind, &output.path, output.size));
        }
        html.push_str("</article>\n");
    }

    html.push_str("</main>\n<footer>\n<h2>Run history</h2>\n");
    if turns.is_empty() {
        html.push_str("<p class=\"meta\">nothing has run yet</p>\n");
    } else {
        html.push_str(
            "<table><thead><tr><th>#</th><th>when</th><th>prompt</th><th>artifacts</th><th>ok</th></tr></thead><tbody>\n",
        );
        for turn in &turns {
            html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                turn.n,
                stamp(turn.finished),
                esc(&turn.prompt),
                esc(&turn.artifacts.join(", ")),
                if turn.ok { "yes" } else { "no" }
            ));
        }
        html.push_str("</tbody></table>\n");
    }
    html.push_str("</footer>\n</body>\n</html>\n");
    Ok(html)
}

/// One output rendered for the report: figures become data URIs, text becomes
/// a `<pre>`, anything else is named rather than guessed at.
fn inline(path: &Path, kind: Kind, relative: &str, size: u64) -> String {
    let label = esc(relative);
    match kind {
        Kind::Image => {
            if size > MAX_INLINE {
                return format!(
                    "<p class=\"meta\">{} · {size} bytes — too large to inline</p>\n",
                    label
                );
            }
            match fs::read(path) {
                Ok(bytes) => format!(
                    "<figure><img src=\"data:{};base64,{}\" alt=\"{}\"><figcaption>{}</figcaption></figure>\n",
                    artifacts::content_type(path),
                    base64(&bytes),
                    label,
                    label
                ),
                Err(_) => format!("<p class=\"meta\">{label} · unreadable</p>\n"),
            }
        }
        Kind::Text => match fs::read(path) {
            Ok(bytes) => {
                let (body, cut) = clip(&String::from_utf8_lossy(&bytes));
                format!(
                    "<details><summary>{label}</summary><pre>{}{}</pre></details>\n",
                    esc(&body),
                    if cut { "\n… truncated" } else { "" }
                )
            }
            Err(_) => format!("<p class=\"meta\">{label} · unreadable</p>\n"),
        },
        Kind::Html => match fs::read(path) {
            Ok(bytes) => {
                let (body, _) = clip(&String::from_utf8_lossy(&bytes));
                format!(
                    "<details><summary>{label} · html output</summary><pre>{}</pre></details>\n",
                    esc(&body)
                )
            }
            Err(_) => format!("<p class=\"meta\">{label} · unreadable</p>\n"),
        },
        Kind::Pdf | Kind::Other => {
            format!("<p class=\"meta\">{label} · {size} bytes (not inlined)</p>\n")
        }
    }
}

/// At most [`MAX_TEXT`] bytes of `text`, cut on a char boundary.
fn clip(text: &str) -> (String, bool) {
    if text.len() <= MAX_TEXT {
        return (text.to_string(), false);
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Unix seconds as `2025-12-23 21:38 UTC`.
fn stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        (rest % 3600) / 60
    )
}

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// MS-DOS time and date fields, as zip headers want them.
fn dos(secs: u64) -> (u16, u16) {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let time =
        ((rest / 3600) as u16) << 11 | (((rest % 3600) / 60) as u16) << 5 | (rest % 60) as u16;
    let date = (year.clamp(1980, 2107) as u16 - 1980) << 9 | (month as u16) << 5 | day as u16;
    (time, date)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A stored (uncompressed) zip archive: no dependency, and every unzipper on
/// the planet reads it.
pub fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (time, date) = dos(now_secs());
    let mut body: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let offset = body.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name = name.as_bytes();
        let name_len = name.len() as u16;
        // Bit 11: filenames are UTF-8, so `à` in a path survives the round trip.
        const FLAGS: u16 = 0x0800;

        body.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        body.extend_from_slice(&20u16.to_le_bytes());
        body.extend_from_slice(&FLAGS.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&time.to_le_bytes());
        body.extend_from_slice(&date.to_le_bytes());
        body.extend_from_slice(&crc.to_le_bytes());
        body.extend_from_slice(&size.to_le_bytes());
        body.extend_from_slice(&size.to_le_bytes());
        body.extend_from_slice(&name_len.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(name);
        body.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&FLAGS.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let directory = body.len() as u32;
    let count = entries.len() as u16;
    let mut out = body;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let word = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(word >> 18) as usize & 63] as char);
        out.push(TABLE[(word >> 12) as usize & 63] as char);
        out.push(match chunk.len() {
            1 => '=',
            _ => TABLE[(word >> 6) as usize & 63] as char,
        });
        out.push(match chunk.len() {
            3 => TABLE[word as usize & 63] as char,
            _ => '=',
        });
    }
    out
}

const STYLE: &str = "\
:root { color-scheme: light dark; }
body { margin: 0 auto; max-width: 52rem; padding: 2rem 1.25rem 4rem;
  font: 16px/1.55 ui-sans-serif, system-ui, sans-serif;
  color: #1b1b1b; background: #fdfdfc; }
@media (prefers-color-scheme: dark) { body { color: #e8e8e6; background: #141414; } }
h1 { font-size: 1.5rem; margin: 0 0 .25rem; }
h2 { font-size: 1.1rem; margin: 0 0 .35rem; }
header { border-bottom: 1px solid #8884; padding-bottom: 1rem; margin-bottom: 2rem; }
article { border: 1px solid #8884; border-radius: 12px; padding: 1rem 1.25rem; margin-bottom: 1.25rem; }
.meta { color: #888; font-size: .85rem; margin: .15rem 0; }
.prompt { font-style: italic; }
figure { margin: 1rem 0 .25rem; }
figure img { max-width: 100%; height: auto; border-radius: 8px; }
figcaption { color: #888; font-size: .8rem; font-family: ui-monospace, monospace; }
details { margin: .5rem 0; }
summary { cursor: pointer; font-family: ui-monospace, monospace; font-size: .85rem; }
pre { overflow-x: auto; font-size: .8rem; background: #8881; padding: .75rem; border-radius: 8px; }
table { border-collapse: collapse; width: 100%; font-size: .85rem; }
th, td { text-align: left; padding: .35rem .5rem; border-bottom: 1px solid #8884; vertical-align: top; }
footer { margin-top: 2.5rem; border-top: 1px solid #8884; padding-top: 1rem; }
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_reference_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn base64_pads_short_tails() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn dates_follow_the_calendar() {
        assert_eq!(stamp(0), "1970-01-01 00:00 UTC");
        // 2024 was a leap year: 2024-02-29 came right after the 28th.
        assert_eq!(stamp(1_709_164_800), "2024-02-29 00:00 UTC");
        assert_eq!(stamp(1_709_251_200), "2024-03-01 00:00 UTC");
    }

    #[test]
    fn the_archive_has_a_local_header_and_a_central_directory() {
        let entries = vec![("a.txt".to_string(), b"hello".to_vec())];
        let bytes = zip(&entries);
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert!(bytes.windows(4).any(|window| window == b"PK\x01\x02"));
        assert!(
            bytes.ends_with(&[0u8; 2]),
            "the end record has an empty comment"
        );
        assert!(bytes.windows(4).any(|window| window == b"PK\x05\x06"));
        // The local header carries the name and the stored bytes verbatim.
        assert!(bytes.windows(5).any(|window| window == b"a.txt"));
        assert!(bytes.windows(5).any(|window| window == b"hello"));
    }

    #[test]
    fn a_report_escapes_what_the_agent_wrote() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".artifacts/plot");
        fs::create_dir_all(dir.join("outputs")).unwrap();
        fs::write(dir.join("run.py"), "print(1)").unwrap();
        fs::write(
            dir.join(artifacts::MANIFEST),
            r#"{"description": "a <b>plot</b>"}"#,
        )
        .unwrap();
        fs::write(dir.join("outputs/notes.txt"), "<script>alert(1)</script>").unwrap();

        let app = crate::App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            None,
            state.path(),
        );
        let project = app.add(root.path(), None).unwrap();
        let html = report(&project).unwrap();
        assert!(html.contains("a &lt;b&gt;plot&lt;/b&gt;"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("notes.txt"));
    }

    #[test]
    fn the_bundle_carries_the_artifacts_and_their_provenance() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".artifacts/plot");
        fs::create_dir_all(dir.join("outputs")).unwrap();
        fs::write(dir.join("run.py"), "print(1)").unwrap();
        fs::write(dir.join("outputs/fig.png"), b"png").unwrap();

        let app = crate::App::load(
            zerostack_client_sdk::Binary::at("/bin/true"),
            "python3".into(),
            None,
            state.path(),
        );
        let project = app.add(root.path(), None).unwrap();
        let bytes = bundle(&project).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("artifacts/plot/run.py"));
        assert!(text.contains("artifacts/plot/outputs/fig.png"));
        assert!(text.contains("provenance.json"));
        assert!(text.contains("README.md"));
    }
}
