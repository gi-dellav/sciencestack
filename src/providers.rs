//! Provider settings the scientist edits from the UI: which provider and
//! model a turn asks, and the API key each provider gets.
//!
//! zerostack reads its own `config.toml`. The daemon keeps its overrides in
//! the state directory and hands them to the child as `--provider`, `--model`
//! and the provider's environment variable, so a key stays out of `ps` output
//! and out of a file other tools might rewrite.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use zerostack_client_sdk::Command;
use zerostack_client_sdk::command::provider_api_key_env;

/// Built-in zerostack providers, in the order the UI lists them.
pub const BUILTINS: &[&str] = &[
    "openrouter",
    "openai",
    "anthropic",
    "gemini",
    "ollama",
    "opencode-zen",
    "opencode-go",
];

/// What the scientist chose, persisted next to the project registry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Provider a turn asks; unset means "whatever zerostack's config says".
    #[serde(default)]
    pub provider: Option<String>,
    /// Model for that provider; unset means the provider's own default.
    #[serde(default)]
    pub model: Option<String>,
    /// API keys by provider name, passed to the child as its env var.
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

/// One provider the UI can pick: a zerostack built-in, or a custom entry the
/// scientist defined in `config.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub name: String,
    /// True for an entry the scientist defined in `config.toml`.
    pub custom: bool,
    /// Env var zerostack reads the key from, when there is one.
    pub env_var: Option<String>,
    pub base_url: Option<String>,
    /// False for the built-ins that take no key (ollama), and for custom
    /// providers with neither `api_key_env` nor a stored key.
    pub needs_key: bool,
}

/// A custom provider as `config.toml` declares it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomProvider {
    pub name: String,
    #[serde(default)]
    pub provider_type: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// The parts of zerostack's `config.toml` this module reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConfigFile {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub custom: Vec<CustomProvider>,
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
        restrict(path);
        Ok(())
    }

    /// Point a turn at the chosen provider and model, with the key in the env
    /// var that provider reads.
    pub fn apply(&self, command: Command, providers: &[Provider]) -> Command {
        let mut command = command;
        if let Some(provider) = self.provider.as_deref() {
            command = command.provider(provider);
        }
        if let Some(model) = self.model.as_deref() {
            command = command.model(model);
        }
        if let Some(provider) = self.provider.as_deref()
            && let Some(key) = self.keys.get(provider).filter(|key| !key.is_empty())
            && let Some(var) = providers
                .iter()
                .find(|candidate| candidate.name == provider)
                .and_then(|candidate| candidate.env_var.clone())
        {
            command = command.api_key_env(var, key);
        }
        command
    }
}

/// Owner-only, like zerostack does for its own config file.
pub(crate) fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}

/// Where zerostack keeps its config file, following its own lookup order:
/// `ZS_CONFIG_DIR`, then `$XDG_CONFIG_HOME/zerostack`, then
/// `$XDG_DATA_HOME/zerostack`. `None` when the file has never been written.
pub fn config_path() -> Option<PathBuf> {
    config_dirs()
        .into_iter()
        .map(|dir| dir.join("config.toml"))
        .find(|path| path.is_file())
}

/// The directories zerostack looks in for its config, in its own order: first
/// `ZS_CONFIG_DIR`, then `$XDG_CONFIG_HOME/zerostack`, then
/// `$XDG_DATA_HOME/zerostack`, each with the home-relative fallback.
pub(crate) fn config_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("ZS_CONFIG_DIR").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(dir).join("zerostack"));
    }
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(dir).join("zerostack"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        let home = PathBuf::from(home);
        dirs.push(home.join(".config/zerostack"));
        dirs.push(home.join(".local/share/zerostack"));
    }
    dirs
}

/// Read the config file when there is one; an unreadable one is the same as
/// no config at all, so the UI still shows the built-ins.
pub fn read_config() -> ConfigFile {
    config_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| parse_config(&text))
        .unwrap_or_default()
}

/// Every provider a scientist can pick: the built-ins, then the custom entries.
pub fn providers(config: &ConfigFile) -> Vec<Provider> {
    let mut list: Vec<Provider> = BUILTINS
        .iter()
        .map(|name| Provider {
            name: (*name).to_string(),
            custom: false,
            env_var: provider_api_key_env(name).map(str::to_string),
            base_url: None,
            needs_key: *name != "ollama",
        })
        .collect();
    for custom in &config.custom {
        // A custom entry named after a built-in keeps the built-in's key
        // lookup, so it is the same provider either way: list it once.
        if list.iter().any(|existing| existing.name == custom.name) {
            continue;
        }
        list.push(Provider {
            name: custom.name.clone(),
            custom: true,
            env_var: custom.api_key_env.clone(),
            base_url: (!custom.base_url.is_empty()).then(|| custom.base_url.clone()),
            // A custom provider without `api_key_env` is keyless on purpose:
            // it never receives a built-in provider's key.
            needs_key: custom.api_key_env.is_some(),
        });
    }
    list
}

/// Parse the handful of fields this module uses out of zerostack's TOML
/// config: the top-level `provider` and `model`, and every
/// `[custom_providers.<name>]` block. Everything else is left to zerostack.
///
/// This is a deliberately narrow reader, not a TOML implementation: it only
/// ever reads, and anything it does not understand is skipped rather than
/// guessed at.
pub fn parse_config(text: &str) -> ConfigFile {
    let mut config = ConfigFile::default();
    // `None` outside a section, `Some(None)` in a section we do not track, and
    // `Some(Some(index))` inside `[custom_providers.<name>]`.
    let mut section: Option<Option<usize>> = None;

    for line in text.lines() {
        let line = strip_comment(line).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_start_matches('[');
            let Some(inner) = header.strip_suffix(']') else {
                continue;
            };
            let parts: Vec<String> = split_key(inner)
                .into_iter()
                .map(|part| unquote_key(&part))
                .collect();
            section = match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["custom_providers", name] => {
                    config.custom.push(CustomProvider {
                        name: name.to_string(),
                        ..CustomProvider::default()
                    });
                    Some(Some(config.custom.len() - 1))
                }
                _ => Some(None),
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let Some(value) = string_value(value.trim()) else {
            continue;
        };
        match section {
            None => match key {
                "provider" => config.provider = Some(value),
                "model" => config.model = Some(value),
                _ => {}
            },
            Some(Some(index)) => {
                let custom = &mut config.custom[index];
                match key {
                    "provider_type" => custom.provider_type = value,
                    "base_url" => custom.base_url = value,
                    "api_key_env" => custom.api_key_env = Some(value),
                    "model" => custom.model = Some(value),
                    _ => {}
                }
            }
            Some(None) => {}
        }
    }
    config.custom.retain(|custom| !custom.name.is_empty());
    config
}

/// Drop a trailing `#` comment that is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' if quote == Some('"') => escaped = true,
            '"' | '\'' => match quote {
                Some(open) if open == character => quote = None,
                None => quote = Some(character),
                _ => {}
            },
            '#' if quote.is_none() => return &line[..index],
            _ => {}
        }
    }
    line
}

/// Split a dotted key path into its parts, respecting surrounding quotes.
fn split_key(key: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for character in key.chars() {
        match character {
            '"' | '\'' => {
                match quote {
                    Some(open) if open == character => quote = None,
                    None => quote = Some(character),
                    _ => {}
                }
                current.push(character);
            }
            '.' if quote.is_none() => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(character),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn unquote_key(key: &str) -> String {
    let key = key.trim();
    if key.len() >= 2
        && ((key.starts_with('"') && key.ends_with('"'))
            || (key.starts_with('\'') && key.ends_with('\'')))
    {
        return key[1..key.len() - 1].to_string();
    }
    key.to_string()
}

/// The value of a TOML string literal, or `None` when the value is anything
/// else (number, bool, array, inline table) so this reader never guesses.
fn string_value(raw: &str) -> Option<String> {
    // `'literal'` strings carry no escapes.
    if let Some(rest) = raw.strip_prefix('\'') {
        return rest.find('\'').map(|end| rest[..end].to_string());
    }
    let rest = raw.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for character in rest.chars() {
        if escaped {
            out.push(match character {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            });
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == '"' {
            return Some(out);
        } else {
            out.push(character);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
model = "~deepseek/deepseek-flash-latest"
provider = "openrouter"   # the default

[retry]
max_attempts = 3

[custom_providers.local-vllm]
provider_type = "openai"
base_url = "http://localhost:8000/v1"
api_key_env = "VLLM_API_KEY"
model = "gemma4"

[custom_providers.gateway]
provider_type = "openai"
base_url = "https://gateway.example.com/v1"

[custom_providers.gateway.headers]
cf-access-client-id = "${CF_ID}"

[mcp_servers]
"#;

    #[test]
    fn reads_defaults_and_custom_providers() {
        let config = parse_config(SAMPLE);
        assert_eq!(config.provider.as_deref(), Some("openrouter"));
        assert_eq!(
            config.model.as_deref(),
            Some("~deepseek/deepseek-flash-latest")
        );
        assert_eq!(config.custom.len(), 2);

        let local = &config.custom[0];
        assert_eq!(local.name, "local-vllm");
        assert_eq!(local.provider_type, "openai");
        assert_eq!(local.base_url, "http://localhost:8000/v1");
        assert_eq!(local.api_key_env.as_deref(), Some("VLLM_API_KEY"));
        assert_eq!(local.model.as_deref(), Some("gemma4"));

        // A sub-table of a custom provider belongs to zerostack, not to us,
        // and must not leak into the entry itself.
        let gateway = &config.custom[1];
        assert_eq!(gateway.name, "gateway");
        assert_eq!(gateway.api_key_env, None);
    }

    #[test]
    fn a_quoted_provider_name_keeps_its_dots() {
        let config =
            parse_config("[custom_providers.\"my.gateway\"]\nprovider_type = \"openai\"\n");
        assert_eq!(config.custom.len(), 1);
        assert_eq!(config.custom[0].name, "my.gateway");
    }

    #[test]
    fn comments_and_non_string_values_are_skipped() {
        let config = parse_config(
            "provider = 'openai' # inline\nmax_tokens = 16384\nmodel = 12\n[custom_providers.x]\nbase_url = \"http://x\"\n",
        );
        assert_eq!(config.provider.as_deref(), Some("openai"));
        assert_eq!(config.model, None);
        assert_eq!(config.custom[0].base_url, "http://x");
    }

    #[test]
    fn builtins_come_first_and_ollama_takes_no_key() {
        let config = parse_config(SAMPLE);
        let list = providers(&config);
        assert_eq!(list[0].name, "openrouter");
        assert_eq!(list[0].env_var.as_deref(), Some("OPENROUTER_API_KEY"));
        assert!(list[0].needs_key);

        let names: Vec<&str> = list.iter().map(|provider| provider.name.as_str()).collect();
        assert_eq!(&names[BUILTINS.len()..], &["local-vllm", "gateway"]);

        let ollama = list
            .iter()
            .find(|provider| provider.name == "ollama")
            .unwrap();
        assert!(!ollama.needs_key);
        let gateway = list
            .iter()
            .find(|provider| provider.name == "gateway")
            .unwrap();
        assert!(
            !gateway.needs_key,
            "a custom provider with no api_key_env is keyless"
        );
    }

    #[test]
    fn a_custom_entry_named_after_a_builtin_is_listed_once() {
        let config = parse_config(
            "[custom_providers.openrouter]\nprovider_type = \"openrouter\"\nbase_url = \"https://openrouter.ai/api/v1\"\n",
        );
        let list = providers(&config);
        assert_eq!(
            list.iter()
                .filter(|provider| provider.name == "openrouter")
                .count(),
            1
        );
        let entry = list
            .iter()
            .find(|provider| provider.name == "openrouter")
            .unwrap();
        assert!(
            !entry.custom,
            "the built-in governs, as it does in zerostack"
        );
    }

    #[test]
    fn settings_round_trip_and_stay_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let mut settings = Settings::load(&path);
        assert_eq!(settings, Settings::default());

        settings.provider = Some("openai".into());
        settings.model = Some("gpt-4o".into());
        settings.keys.insert("openai".into(), "sk-secret".into());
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
    fn apply_points_the_command_at_the_chosen_provider() {
        let mut settings = Settings {
            provider: Some("local-vllm".into()),
            model: Some("gemma4".into()),
            ..Settings::default()
        };
        settings.keys.insert("local-vllm".into(), "vllm-key".into());
        let list = providers(&parse_config(SAMPLE));

        let command = settings.apply(Command::from_program("/bin/true"), &list);
        let line = command.to_string();
        assert!(line.contains("--provider=local-vllm"), "{line}");
        assert!(line.contains("--model=gemma4"), "{line}");

        // Nothing chosen yet: the command is left to zerostack's own config.
        let untouched = Settings::default().apply(Command::from_program("/bin/true"), &list);
        assert!(!untouched.to_string().contains("--provider"));
    }
}
