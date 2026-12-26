//! MCP servers the scientist turns on from the UI: the catalog of servers the
//! workbench knows how to wire, and the choices made about each of them.
//!
//! stdio servers (and plain URL servers) reach zerostack as `--custom-mcp` /
//! `--custom-mcp-http` flags, with their API keys in the child's environment,
//! so a key never lands in a config file. A URL server that authenticates with
//! OAuth cannot be expressed on the command line — the flag would override the
//! config entry and lose its `oauth` field — so those servers are written into
//! zerostack's own config as `[mcp_servers.<name>]` blocks that sciencestack
//! marks as its own and removes again when the server is turned off.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use zerostack_client_sdk::Command;

/// How a server is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A command zerostack runs and talks to over stdin/stdout.
    Stdio,
    /// A URL zerostack talks to over streamable HTTP.
    Http,
}

/// One environment variable a server reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Var {
    pub key: &'static str,
    /// What the variable is for, in a few words.
    pub hint: &'static str,
    /// Value used when the scientist leaves the field empty.
    pub default: Option<&'static str>,
    /// True for a credential: never sent back to the UI.
    pub secret: bool,
}

/// One MCP server the UI can set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Server {
    pub name: &'static str,
    pub title: &'static str,
    /// One phrase, for the row in the dialog.
    pub summary: &'static str,
    pub docs: &'static str,
    pub kind: Kind,
    /// The default stdio command line, or the default URL.
    pub default: &'static str,
    /// What to run once to get the server on this machine, if anything.
    pub install: Option<&'static str>,
    /// True for a hosted server that needs `zerostack`'s `/mcp login`.
    pub oauth: bool,
    /// How to get an account, a login or a local service working, for a server
    /// that cannot be switched on from this dialog alone.
    pub setup: Option<&'static str>,
    pub vars: &'static [Var],
}

/// Every server the workbench knows, in the order the UI lists them.
pub const CATALOG: &[Server] = &[
    Server {
        name: "scite",
        title: "Scite",
        summary: "Smart Citations and full-text papers, to quote evidence and check references.",
        docs: "https://scite.ai/mcp",
        kind: Kind::Http,
        default: "https://api.scite.ai/mcp",
        install: None,
        oauth: true,
        setup: Some(
            "Needs a paid Scite plan or a free trial, and a one-time browser login: enable \
             it, run zerostack in the project and type /mcp login scite, then approve the \
             login in the browser that opens. The token is stored once and reused.",
        ),
        vars: &[],
    },
    Server {
        name: "zotero",
        title: "Zotero",
        summary: "Search, read and annotate the papers in your own Zotero library.",
        docs: "https://github.com/54yyyu/zotero-mcp",
        kind: Kind::Stdio,
        default: "zotero-mcp",
        install: Some("uv tool install zotero-mcp-server"),
        oauth: false,
        setup: Some(
            "Needs Zotero 7 or later running on this machine: install it with uv tool install \
             zotero-mcp-server, then in Zotero open Settings, Advanced, and tick \"Allow \
             other applications on this computer to communicate with Zotero\". Reading works \
             as is; to write notes and tags run zotero-mcp authorize-local once, or fill in \
             the web API key and library ID below.",
        ),
        vars: &[
            Var {
                key: "ZOTERO_LOCAL",
                hint: "read the library straight from your local Zotero",
                default: Some("true"),
                secret: false,
            },
            Var {
                key: "ZOTERO_API_KEY",
                hint: "write through the web API (Zotero below 10)",
                default: None,
                secret: true,
            },
            Var {
                key: "ZOTERO_LIBRARY_ID",
                hint: "the library that web API writes to",
                default: None,
                secret: false,
            },
        ],
    },
    Server {
        name: "arxiv",
        title: "arXiv",
        summary: "arXiv papers kept on disk: LaTeX sections, BibTeX and topic watches.",
        docs: "https://github.com/blazickjp/arxiv-mcp-server",
        kind: Kind::Stdio,
        // The server needs Python 3.11+; without the hint uvx resolves the
        // newest release the default interpreter allows, and on an older one
        // that is a CLI with no MCP server in it.
        default: "uvx --python 3.11 arxiv-mcp-server",
        install: None,
        oauth: false,
        setup: None,
        vars: &[],
    },
    Server {
        name: "pubmed",
        title: "PubMed",
        summary: "Search PubMed and Europe PMC, fetch abstracts, MeSH terms and full text.",
        docs: "https://github.com/cyanheads/pubmed-mcp-server",
        kind: Kind::Stdio,
        default: "npx -y @cyanheads/pubmed-mcp-server",
        install: None,
        oauth: false,
        setup: Some(
            "Needs Node.js 24 or newer (the server declares node >= 24): with an older one \
             it exits at startup and the agent sees no PubMed tools. Enable it, then ask a \
             turn to search PubMed. An NCBI API key is optional and only raises the rate \
             limit; a Unpaywall email unlocks full text outside PMC.",
        ),
        vars: &[
            Var {
                key: "NCBI_API_KEY",
                hint: "raises NCBI's rate limit",
                default: None,
                secret: true,
            },
            Var {
                key: "UNPAYWALL_EMAIL",
                hint: "your email, for Unpaywall full-text lookups",
                default: None,
                secret: false,
            },
        ],
    },
    Server {
        name: "biomcp",
        title: "BioMCP",
        summary: "Trials, drugs, genes, variants and papers from public biomedical sources.",
        docs: "https://biomcp.org/",
        kind: Kind::Http,
        default: "https://biomcp.org/mcp",
        install: None,
        oauth: true,
        setup: Some(
            "Free, hosted at biomcp.org. Enable it, run zerostack in the project and type \
             /mcp login biomcp, then sign in with Google in the browser that opens.",
        ),
        vars: &[],
    },
    Server {
        name: "biorender",
        title: "BioRender",
        summary: "BioRender's icon library and figure tools for publication-quality visuals.",
        docs: "https://mcpservers.org/servers/biorender-mcp",
        kind: Kind::Http,
        default: "https://mcp.services.biorender.com/mcp",
        install: None,
        oauth: true,
        setup: Some(
            "Hosted by BioRender; some tools need an eligible account or plan. Enable it, \
             run zerostack in the project and type /mcp login biorender, then approve the \
             login in the browser that opens.",
        ),
        vars: &[],
    },
];

/// One server as the scientist configured it. Empty fields mean "the catalog's
/// default".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub url: String,
    /// Values for the server's environment variables, by name.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl Server {
    /// The command line to run, or the URL to reach, default included.
    pub fn target(&self, entry: &Entry) -> String {
        let chosen = match self.kind {
            Kind::Stdio => &entry.command,
            Kind::Http => &entry.url,
        };
        let chosen = chosen.trim();
        if chosen.is_empty() {
            self.default.to_string()
        } else {
            chosen.to_string()
        }
    }

    /// The environment variables this server gets: what the scientist typed,
    /// over the catalog's defaults, skipping the empty ones.
    pub fn env(&self, entry: &Entry) -> Vec<(String, String)> {
        self.vars
            .iter()
            .filter_map(|var| {
                let value = entry
                    .env
                    .get(var.key)
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty())
                    .or(var.default)?;
                Some((var.key.to_string(), value.to_string()))
            })
            .collect()
    }

    /// True while this server must be written into zerostack's own config
    /// rather than passed on the command line.
    fn in_config(&self) -> bool {
        self.kind == Kind::Http && self.oauth
    }
}

/// What the scientist chose, persisted next to the project registry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub servers: BTreeMap<String, Entry>,
}

impl Settings {
    /// Read the settings file; a missing or unreadable one means defaults.
    pub fn load(path: &Path) -> Settings {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Write the settings file, owner-only: it holds API keys.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json).with_context(|| format!("writing {}", path.display()))?;
        crate::providers::restrict(path);
        Ok(())
    }

    /// One server's entry, empty when it was never configured.
    pub fn entry(&self, name: &str) -> Entry {
        self.servers.get(name).cloned().unwrap_or_default()
    }
}

/// The catalog entry for `name`.
pub fn server(name: &str) -> Option<&'static Server> {
    CATALOG.iter().find(|server| server.name == name)
}

/// Hand every enabled server to a zerostack run.
pub fn apply(settings: &Settings, command: Command) -> Command {
    let mut command = command;
    for server in CATALOG {
        let entry = settings.entry(server.name);
        if !entry.enabled {
            continue;
        }
        if server.in_config() {
            // Written to zerostack's config instead; a flag here would replace
            // that entry and drop its `oauth` field.
            continue;
        }
        let target = server.target(&entry);
        if target.is_empty() {
            continue;
        }
        command = match server.kind {
            Kind::Stdio => {
                let mut command = command.custom_mcp(server.name, &target);
                for (key, value) in server.env(&entry) {
                    command = command.env(key, value);
                }
                command
            }
            Kind::Http => command.custom_mcp_http(server.name, &target),
        };
    }
    command
}

/// Comment that marks a block sciencestack owns in zerostack's config file.
const MARKER: &str = "# managed by sciencestack";

/// Write the enabled OAuth servers into zerostack's config, and take out the
/// ones that are no longer enabled. Only blocks carrying [`MARKER`] are
/// touched, so a hand-written `[mcp_servers.<name>]` stays exactly as it is.
pub fn sync_config(settings: &Settings) -> Result<()> {
    let desired: Vec<(String, String)> = CATALOG
        .iter()
        .filter(|server| server.in_config())
        .filter_map(|server| {
            let entry = settings.entry(server.name);
            let target = server.target(&entry);
            (entry.enabled && !target.is_empty()).then(|| (server.name.to_string(), target))
        })
        .collect();
    let Some(path) = config_target(&desired)? else {
        return Ok(());
    };
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let updated = rewrite(&existing, &desired);
    if updated != existing {
        fs::write(&path, updated).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}

/// The file zerostack will read, or `None` when there is nothing to write.
/// A non-TOML config is refused rather than shadowed by a new `config.toml`.
fn config_target(desired: &[(String, String)]) -> Result<Option<PathBuf>> {
    for dir in crate::providers::config_dirs() {
        for name in ["config.toml", "config.yaml", "config.yml", "config.json"] {
            let path = dir.join(name);
            if path.is_file() {
                if name == "config.toml" {
                    return Ok(Some(path));
                }
                if desired.is_empty() {
                    return Ok(None);
                }
                bail!(
                    "zerostack reads {}; add [mcp_servers.<name>] with url and oauth = true \
                     by hand, or point sciencestack at a TOML config",
                    path.display()
                );
            }
        }
    }
    if desired.is_empty() {
        return Ok(None);
    }
    // Nothing yet: zerostack creates its config in the lowest-priority
    // directory, unless ZS_CONFIG_DIR says where.
    let dirs = crate::providers::config_dirs();
    let dir = dirs
        .last()
        .cloned()
        .context("no config directory to write to")?;
    Ok(Some(dir.join("config.toml")))
}

/// Replace the managed blocks in `text` with `desired`.
fn rewrite(text: &str, desired: &[(String, String)]) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if owned_block(&lines, index).is_some() {
            index += 1;
            while index < lines.len() && !is_table_header(lines[index]) {
                index += 1;
            }
            continue;
        }
        kept.push(lines[index]);
        index += 1;
    }
    while kept.last().is_some_and(|line| line.trim().is_empty()) {
        kept.pop();
    }

    let mut sections = String::new();
    for (name, url) in desired {
        sections.push_str(&format!(
            "\n[mcp_servers.{name}]\n{MARKER}\nurl = \"{url}\"\noauth = true\n"
        ));
    }

    let mut out = kept.join("\n");
    if !sections.is_empty() {
        if !out.trim().is_empty() {
            out.push('\n');
        }
        out.push_str(&sections);
    } else if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The name of the server whose block starts at `index`, when that block is one
/// sciencestack wrote.
fn owned_block(lines: &[&str], index: usize) -> Option<String> {
    let header = lines[index].trim();
    let inner = header.strip_prefix('[')?.strip_suffix(']')?;
    let inner = inner.trim().trim_matches('"');
    let (table, name) = inner.split_once('.')?;
    if table.trim() != "mcp_servers" {
        return None;
    }
    let name = name.trim().trim_matches('"');
    if !CATALOG
        .iter()
        .any(|server| server.in_config() && server.name == name)
    {
        return None;
    }
    let marker = lines[index + 1..]
        .iter()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim())?;
    (marker == MARKER).then(|| name.to_string())
}

fn is_table_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// True while zerostack holds an OAuth token for `name`, i.e. the scientist ran
/// `/mcp login <name>`.
pub fn logged_in(name: &str) -> bool {
    crate::providers::config_dirs()
        .into_iter()
        .any(|dir| dir.join("mcp-oauth").join(format!("{name}.json")).is_file())
}

/// True when the program a stdio command line starts is runnable here, so the
/// dialog can say a server still has to be installed.
pub fn installed(target: &str) -> bool {
    let Some(program) = target.split_whitespace().next() else {
        return false;
    };
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(program);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(name: &str, entry: Entry) -> Settings {
        let mut settings = Settings::default();
        settings.servers.insert(name.to_string(), entry);
        settings
    }

    #[test]
    fn the_catalog_lists_each_server_once_with_one_phrase() {
        let mut names: Vec<&str> = CATALOG.iter().map(|server| server.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CATALOG.len());
        for server in CATALOG {
            assert!(!server.summary.trim().is_empty(), "{}", server.name);
            assert!(server.summary.ends_with('.'), "{}", server.name);
            assert!(server.default.starts_with("http") == (server.kind == Kind::Http));
        }
        // A stdio command line must name the program first, and a hosted
        // server is the only kind that can ask for a login.
        assert!(CATALOG.iter().any(|server| server.oauth));
    }

    /// Every server that needs a login has to say how to get one, since the
    /// help popup exists for exactly those.
    #[test]
    fn a_server_that_needs_a_login_explains_how_to_get_one() {
        for server in CATALOG {
            if server.oauth {
                let setup = server.setup.unwrap_or_else(|| panic!("{} has no setup", server.name));
                assert!(setup.contains("/mcp login"), "{}: {setup}", server.name);
            }
            if let Some(setup) = server.setup {
                assert!(setup.trim().ends_with('.'), "{}", server.name);
            }
        }
        assert!(CATALOG.iter().any(|server| server.setup.is_some()));
        assert!(CATALOG.iter().any(|server| server.setup.is_none()));
    }

    #[test]
    fn settings_round_trip_and_stay_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let mut settings = Settings::default();
        let mut entry = Entry {
            enabled: true,
            command: "uvx arxiv-mcp-server --storage-path /tmp/papers".into(),
            ..Entry::default()
        };
        entry.env.insert("NCBI_API_KEY".into(), "secret".into());
        settings.servers.insert("arxiv".into(), entry);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn a_stdio_server_reaches_the_run_with_its_environment() {
        let mut entry = Entry {
            enabled: true,
            ..Entry::default()
        };
        entry.env.insert("ZOTERO_LOCAL".into(), "false".into());
        let command = apply(
            &settings("zotero", entry),
            Command::from_program("/bin/true"),
        );
        let line = command.to_string();
        assert!(line.contains("--custom-mcp=zotero=zotero-mcp"), "{line}");
        let env: Vec<(String, String)> = command
            .extra_env()
            .iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        assert!(env.contains(&("ZOTERO_LOCAL".into(), "false".into())), "{env:?}");
        assert!(!env.iter().any(|(key, _)| key == "ZOTERO_API_KEY"));
    }

    #[test]
    fn a_disabled_server_is_left_out_and_a_url_one_needs_no_config() {
        let off = apply(
            &settings(
                "zotero",
                Entry {
                    enabled: false,
                    ..Entry::default()
                },
            ),
            Command::from_program("/bin/true"),
        );
        assert!(!off.to_string().contains("--custom-mcp"));

        let http = apply(
            &settings(
                "pubmed",
                Entry {
                    enabled: true,
                    url: "https://example.com/mcp".into(),
                    ..Entry::default()
                },
            ),
            Command::from_program("/bin/true"),
        );
        let line = http.to_string();
        assert!(line.contains("--custom-mcp=pubmed=npx -y @cyanheads/pubmed-mcp-server"), "{line}");
    }

    #[test]
    fn an_oauth_server_is_left_to_the_config_file() {
        let command = apply(
            &settings(
                "biomcp",
                Entry {
                    enabled: true,
                    ..Entry::default()
                },
            ),
            Command::from_program("/bin/true"),
        );
        assert!(!command.to_string().contains("biomcp"));
    }

    #[test]
    fn an_edited_command_line_replaces_the_default() {
        let server = server("arxiv").unwrap();
        let entry = Entry {
            command: "  uvx arxiv-mcp-server --storage-path /data/papers ".into(),
            ..Entry::default()
        };
        assert_eq!(
            server.target(&entry),
            "uvx arxiv-mcp-server --storage-path /data/papers"
        );
        assert_eq!(
            server.target(&Entry::default()),
            "uvx --python 3.11 arxiv-mcp-server"
        );
    }

    #[test]
    fn the_managed_blocks_replace_the_old_ones_and_leave_the_rest_alone() {
        let before = "\
model = \"openrouter/x\"

[mcp_servers.mine]
command = \"mine\"
oauth = true

[mcp_servers.scite]
# managed by sciencestack
url = \"https://old.example.com/mcp\"
oauth = true

[custom_providers.x]
base_url = \"http://x\"
";
        let after = rewrite(
            before,
            &[("biomcp".into(), "https://biomcp.org/mcp".into())],
        );
        assert!(after.contains("[mcp_servers.mine]\ncommand = \"mine\""), "{after}");
        assert!(after.contains("[custom_providers.x]"), "{after}");
        assert!(!after.contains("old.example.com"), "{after}");
        assert!(
            after.contains("[mcp_servers.biomcp]\n# managed by sciencestack\nurl = \"https://biomcp.org/mcp\"\noauth = true\n"),
            "{after}"
        );

        // Turning everything off takes the managed blocks out and nothing else.
        let bare = rewrite(&after, &[]);
        assert!(!bare.contains("biomcp"), "{bare}");
        assert!(!bare.contains(MARKER), "{bare}");
        assert!(bare.contains("[mcp_servers.mine]"), "{bare}");
    }

    #[test]
    fn a_hand_written_block_is_never_rewritten() {
        let before = "[mcp_servers.scite]\nurl = \"https://my.example.com/mcp\"\n";
        assert_eq!(rewrite(before, &[]), before);
        let with_ours = rewrite(before, &[("scite".into(), "https://api.scite.ai/mcp".into())]);
        assert!(with_ours.contains("my.example.com"), "{with_ours}");
        assert!(with_ours.contains("api.scite.ai"), "{with_ours}");
    }

    #[test]
    fn a_program_on_the_path_is_found() {
        assert!(installed("sh -c true"));
        assert!(!installed("no-such-program-for-sciencestack-tests"));
        assert!(!installed(""));
    }
}
