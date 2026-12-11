//! Configuration path resolution, layer precedence and the stable identity.
//!
//! One optional-key TOML file, four precedence layers (CLI flags → environment
//! → config file → defaults) and a `server_id` generated once and persisted on
//! first run. Nothing in the file or the logs is client data.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Port used when no layer supplies one.
pub const DEFAULT_PORT: u16 = 8787;

/// Environment variable that selects the config file.
pub const CONFIG_ENV: &str = "MAPFI_CONFIG";
/// Environment variable that sets `port`.
pub const PORT_ENV: &str = "MAPFI_PORT";
/// Environment variable that sets `name`.
pub const NAME_ENV: &str = "MAPFI_NAME";
/// Environment variable that sets `server_id`.
pub const SERVER_ID_ENV: &str = "MAPFI_SERVER_ID";
/// Environment variable that sets `nic_mbps`.
pub const NIC_MBPS_ENV: &str = "MAPFI_NIC_MBPS";

/// Highest accepted `nic_mbps` value.
pub const MAX_NIC_MBPS: u32 = 100_000;
/// Longest accepted `name`, in characters and in bytes for the default.
pub const MAX_NAME_CHARS: usize = 63;
/// Name used when the host name sanitizes to nothing.
pub const FALLBACK_NAME: &str = "mapfi-server";

/// The resolved configuration of one run.
#[derive(Debug, Clone)]
pub struct Config {
    /// Port to bind; `0` asks the OS for an ephemeral port.
    pub port: u16,
    /// Stable identity, 32 lowercase hex characters.
    pub server_id: String,
    /// Display name, 1–63 characters.
    pub name: String,
    /// Wired NIC speed, informational; `None` omits it from `hello`.
    pub nic_mbps: Option<u32>,
}

/// Raw CLI values, still unparsed, each empty string meaning "not supplied".
#[derive(Debug, Default, Clone)]
pub struct Overrides {
    pub config: Option<PathBuf>,
    pub port: Option<String>,
    pub name: Option<String>,
    pub server_id: Option<String>,
    pub nic_mbps: Option<String>,
}

impl Overrides {
    fn raw(&self) -> RawValues {
        RawValues {
            port: non_empty(self.port.as_deref()),
            name: non_empty(self.name.as_deref()),
            server_id: non_empty(self.server_id.as_deref()),
            nic_mbps: non_empty(self.nic_mbps.as_deref()),
        }
    }
}

/// One unvalidated layer of string values.
#[derive(Debug, Default, Clone)]
pub struct RawValues {
    pub port: Option<String>,
    pub name: Option<String>,
    pub server_id: Option<String>,
    pub nic_mbps: Option<String>,
}

/// The config-file layer. Integers are `i64` so out-of-range values parse and
/// can be rejected instead of silently failing to deserialize.
#[derive(Debug, Default, Clone, Deserialize, Serialize)]
pub struct FileValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nic_mbps: Option<i64>,
}

/// The three supplied layers that precede the defaults.
#[derive(Debug, Default, Clone)]
pub struct Layers {
    pub file: FileValues,
    pub env: RawValues,
    pub cli: RawValues,
}

/// Outcome of layer resolution, before the identity is persisted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub port: u16,
    pub name: String,
    pub nic_mbps: Option<u32>,
    /// A `server_id` supplied by CLI or environment; applies to this run only.
    pub supplied_server_id: Option<String>,
}

/// Typed startup failure; every message is one short ASCII line with no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    InvalidPort,
    InvalidNicMbps,
    InvalidName,
    InvalidServerId,
    InvalidConfigFile,
    UnreadableConfig,
    UnwritableConfig,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::InvalidPort => "invalid port: expected an integer 0-65535",
            Self::InvalidNicMbps => "invalid nic_mbps: expected an integer 0-100000",
            Self::InvalidName => "invalid name: expected 1-63 characters",
            Self::InvalidServerId => "invalid server_id: expected 32 lowercase hex characters",
            Self::InvalidConfigFile => "config file is not valid TOML",
            Self::UnreadableConfig => "cannot read config file",
            Self::UnwritableConfig => "cannot write config file",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ConfigError {}

/// Loads the configuration of one run, creating and seeding the config file on
/// first run.
pub fn load_config(cli: &Overrides) -> Result<Config, ConfigError> {
    let env_config = env_value(CONFIG_ENV);
    let path = resolve_path(cli.config.as_deref(), env_config.as_deref());
    let file = read_file(&path)?;
    let env = RawValues {
        port: env_value(PORT_ENV),
        name: env_value(NAME_ENV),
        server_id: env_value(SERVER_ID_ENV),
        nic_mbps: env_value(NIC_MBPS_ENV),
    };
    let layers = Layers {
        file: file.clone(),
        env,
        cli: cli.raw(),
    };
    let resolved = resolve(&layers)?;
    let persisted = ensure_server_id(&path, file.server_id.clone())?;
    Ok(Config {
        port: resolved.port,
        server_id: resolved.supplied_server_id.unwrap_or(persisted),
        name: resolved.name,
        nic_mbps: resolved.nic_mbps,
    })
}

/// Resolves the four layers and validates every value any of them supplies,
/// including a value that loses precedence.
pub fn resolve(layers: &Layers) -> Result<Resolved, ConfigError> {
    let file_port = layers.file.port.map(validate_port).transpose()?;
    let env_port = layers.env.port.as_deref().map(parse_port).transpose()?;
    let cli_port = layers.cli.port.as_deref().map(parse_port).transpose()?;
    let port = cli_port.or(env_port).or(file_port).unwrap_or(DEFAULT_PORT);

    for value in [&layers.file.name, &layers.env.name, &layers.cli.name]
        .into_iter()
        .flatten()
    {
        validate_name(value)?;
    }
    let name = layers
        .cli
        .name
        .clone()
        .or_else(|| layers.env.name.clone())
        .or_else(|| layers.file.name.clone())
        .unwrap_or_else(host_name);

    for value in [
        &layers.file.server_id,
        &layers.env.server_id,
        &layers.cli.server_id,
    ]
    .into_iter()
    .flatten()
    {
        validate_server_id(value)?;
    }
    let supplied_server_id = layers
        .cli
        .server_id
        .clone()
        .or_else(|| layers.env.server_id.clone());

    let file_nic = layers.file.nic_mbps.map(validate_nic).transpose()?;
    let env_nic = layers.env.nic_mbps.as_deref().map(parse_nic).transpose()?;
    let cli_nic = layers.cli.nic_mbps.as_deref().map(parse_nic).transpose()?;
    let nic_mbps = match (cli_nic, env_nic, file_nic) {
        (Some(value), _, _) => value,
        (None, Some(value), _) => value,
        (None, None, Some(value)) => value,
        (None, None, None) => None,
    };

    Ok(Resolved {
        port,
        name,
        nic_mbps,
        supplied_server_id,
    })
}

/// Resolves the config file path: CLI flag → environment → default directory.
pub fn resolve_path(cli: Option<&Path>, env: Option<&str>) -> PathBuf {
    if let Some(path) = cli {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    if let Some(path) = env {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    default_path()
}

/// `dirs::config_dir()/mapfi/config.toml`, resolved by a cross-platform API.
pub fn default_path() -> PathBuf {
    match dirs::config_dir() {
        Some(dir) => dir.join("mapfi").join("config.toml"),
        None => PathBuf::from("mapfi").join("config.toml"),
    }
}

/// Strips control characters, truncates to 63 bytes on a character boundary and
/// falls back to `mapfi-server` when nothing remains.
pub fn sanitize_name(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let mut out = String::new();
    for ch in cleaned.chars() {
        if out.len() + ch.len_utf8() > MAX_NAME_CHARS {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        FALLBACK_NAME.to_string()
    } else {
        out
    }
}

fn host_name() -> String {
    let raw = gethostname::gethostname();
    sanitize_name(&raw.to_string_lossy())
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value.filter(|v| !v.is_empty()).map(str::to_string)
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|value| !value.is_empty())
}

fn read_file(path: &Path) -> Result<FileValues, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|_| ConfigError::InvalidConfigFile),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(FileValues::default()),
        Err(_) => Err(ConfigError::UnreadableConfig),
    }
}

fn ensure_server_id(path: &Path, existing: Option<String>) -> Result<String, ConfigError> {
    if let Some(id) = existing {
        return Ok(id);
    }
    let generated = uuid::Uuid::new_v4().simple().to_string();
    match fs::metadata(path) {
        Ok(_) => {
            let text = fs::read_to_string(path).map_err(|_| ConfigError::UnreadableConfig)?;
            let mut values: FileValues =
                toml::from_str(&text).map_err(|_| ConfigError::InvalidConfigFile)?;
            values.server_id = Some(generated.clone());
            let text = toml::to_string(&values).map_err(|_| ConfigError::UnwritableConfig)?;
            fs::write(path, text).map_err(|_| ConfigError::UnwritableConfig)?;
        }
        Err(_) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|_| ConfigError::UnwritableConfig)?;
                }
            }
            let contents = format!("server_id = \"{generated}\"\n");
            create_private(path, &contents)?;
        }
    }
    Ok(generated)
}

fn create_private(path: &Path, contents: &str) -> Result<(), ConfigError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| ConfigError::UnwritableConfig)?;
    file.write_all(contents.as_bytes())
        .map_err(|_| ConfigError::UnwritableConfig)?;
    Ok(())
}

fn validate_port(value: i64) -> Result<u16, ConfigError> {
    u16::try_from(value).map_err(|_| ConfigError::InvalidPort)
}

fn parse_port(raw: &str) -> Result<u16, ConfigError> {
    raw.parse::<i64>()
        .map_err(|_| ConfigError::InvalidPort)
        .and_then(validate_port)
}

fn validate_nic(value: i64) -> Result<Option<u32>, ConfigError> {
    if !(0..=i64::from(MAX_NIC_MBPS)).contains(&value) {
        return Err(ConfigError::InvalidNicMbps);
    }
    let value = value as u32;
    Ok(if value == 0 { None } else { Some(value) })
}

fn parse_nic(raw: &str) -> Result<Option<u32>, ConfigError> {
    raw.parse::<i64>()
        .map_err(|_| ConfigError::InvalidNicMbps)
        .and_then(validate_nic)
}

fn validate_name(value: &str) -> Result<(), ConfigError> {
    let chars = value.chars().count();
    if (1..=MAX_NAME_CHARS).contains(&chars) {
        Ok(())
    } else {
        Err(ConfigError::InvalidName)
    }
}

fn validate_server_id(value: &str) -> Result<(), ConfigError> {
    let valid = value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if valid {
        Ok(())
    } else {
        Err(ConfigError::InvalidServerId)
    }
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;

    fn layers(file: FileValues, env: RawValues, cli: RawValues) -> Layers {
        Layers { file, env, cli }
    }

    fn cli(
        port: Option<&str>,
        name: Option<&str>,
        server_id: Option<&str>,
        nic: Option<&str>,
    ) -> RawValues {
        RawValues {
            port: port.map(str::to_string),
            name: name.map(str::to_string),
            server_id: server_id.map(str::to_string),
            nic_mbps: nic.map(str::to_string),
        }
    }

    #[test]
    fn test_T_cfg_precedence_unit_cli_wins_over_every_layer() {
        let resolved = resolve(&layers(
            FileValues {
                port: Some(1111),
                server_id: Some("a".repeat(32)),
                name: Some("file-name".into()),
                nic_mbps: Some(111),
            },
            cli(None, None, None, None),
            cli(
                Some("3333"),
                Some("cli-name"),
                Some("c".repeat(32).as_str()),
                Some("333"),
            ),
        ))
        .expect("resolves");
        assert_eq!(resolved.port, 3333);
        assert_eq!(resolved.name, "cli-name");
        assert_eq!(resolved.nic_mbps, Some(333));
        assert_eq!(resolved.supplied_server_id, Some("c".repeat(32)));
    }

    #[test]
    fn test_T_cfg_precedence_unit_env_wins_over_file() {
        let resolved = resolve(&layers(
            FileValues {
                port: Some(1111),
                name: Some("file-name".into()),
                nic_mbps: Some(111),
                server_id: None,
            },
            cli(Some("2222"), Some("env-name"), None, Some("222")),
            cli(None, None, None, None),
        ))
        .expect("resolves");
        assert_eq!(resolved.port, 2222);
        assert_eq!(resolved.name, "env-name");
        assert_eq!(resolved.nic_mbps, Some(222));
    }

    #[test]
    fn test_T_cfg_fields_unit_file_and_defaults() {
        let resolved = resolve(&layers(
            FileValues {
                port: Some(0),
                name: Some("from-file".into()),
                nic_mbps: Some(1000),
                server_id: None,
            },
            RawValues::default(),
            RawValues::default(),
        ))
        .expect("resolves");
        assert_eq!(resolved.port, 0, "port 0 is a value, not an absence");
        assert_eq!(resolved.name, "from-file");
        assert_eq!(resolved.nic_mbps, Some(1000));

        let defaults = resolve(&layers(
            FileValues::default(),
            RawValues::default(),
            RawValues::default(),
        ))
        .expect("resolves");
        assert_eq!(defaults.port, DEFAULT_PORT);
        assert_eq!(defaults.nic_mbps, None);
        assert!(!defaults.name.is_empty());
        assert!(defaults.name.chars().count() <= MAX_NAME_CHARS);
    }

    #[test]
    fn test_T_cfg_fields_unit_nic_zero_omits_and_wins() {
        let resolved = resolve(&layers(
            FileValues {
                nic_mbps: Some(500),
                ..FileValues::default()
            },
            cli(None, None, None, Some("1000")),
            cli(None, None, None, Some("0")),
        ))
        .expect("resolves");
        assert_eq!(resolved.nic_mbps, None, "an explicit 0 beats a lower layer");
    }

    #[test]
    fn test_T_cfg_bad_value_unit_every_layer_is_validated() {
        let cases: Vec<Layers> = vec![
            layers(
                FileValues {
                    port: Some(-1),
                    ..FileValues::default()
                },
                RawValues::default(),
                RawValues::default(),
            ),
            layers(
                FileValues::default(),
                cli(Some("abc"), None, None, None),
                RawValues::default(),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(Some("70000"), None, None, None),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(None, Some(&"n".repeat(64)), None, None),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(None, None, Some("not-a-server-id"), None),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(None, None, Some(&"A".repeat(32)), None),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(None, None, None, Some("100001")),
            ),
            layers(
                FileValues {
                    nic_mbps: Some(-5),
                    ..FileValues::default()
                },
                RawValues::default(),
                RawValues::default(),
            ),
            layers(
                FileValues::default(),
                RawValues::default(),
                cli(None, Some(""), None, None),
            ),
        ];
        for layers in cases {
            assert!(resolve(&layers).is_err(), "case must be a startup error");
        }
    }

    #[test]
    fn test_T_cfg_bad_value_unit_losing_layer_still_validated() {
        let result = resolve(&layers(
            FileValues {
                port: Some(-1),
                ..FileValues::default()
            },
            RawValues::default(),
            cli(Some("8787"), None, None, None),
        ));
        assert_eq!(result, Err(ConfigError::InvalidPort));
    }

    #[test]
    fn test_T_cfg_err_messages_are_short_ascii() {
        let errors = [
            ConfigError::InvalidPort,
            ConfigError::InvalidNicMbps,
            ConfigError::InvalidName,
            ConfigError::InvalidServerId,
            ConfigError::InvalidConfigFile,
            ConfigError::UnreadableConfig,
            ConfigError::UnwritableConfig,
        ];
        for error in errors {
            let text = error.to_string();
            assert!(text.is_ascii());
            assert!(!text.contains('\n'));
            assert!(text.len() <= 72);
        }
    }

    #[test]
    fn test_T_cfg_path_unit_resolve_path_precedence() {
        let cli_path = Path::new("/tmp/cli.toml");
        assert_eq!(
            resolve_path(Some(cli_path), Some("/tmp/env.toml")),
            PathBuf::from("/tmp/cli.toml")
        );
        assert_eq!(
            resolve_path(None, Some("/tmp/env.toml")),
            PathBuf::from("/tmp/env.toml")
        );
        assert_eq!(resolve_path(Some(Path::new("")), Some("")), default_path());
        assert!(default_path().ends_with(Path::new("mapfi").join("config.toml")));
    }

    #[test]
    fn test_T_cfg_path_unit_server_id_shape() {
        let generated = uuid::Uuid::new_v4().simple().to_string();
        assert_eq!(generated.len(), 32);
        assert!(generated
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        assert!(validate_server_id(&generated).is_ok());
    }

    #[test]
    fn test_T_cfg_fields_unit_name_sanitization() {
        assert_eq!(sanitize_name("Study\u{7}NUC"), "StudyNUC");
        assert_eq!(sanitize_name("\u{1}\u{2}"), FALLBACK_NAME);
        assert_eq!(sanitize_name(""), FALLBACK_NAME);
        assert!(sanitize_name(&"x".repeat(200)).len() <= MAX_NAME_CHARS);
        let unicode = sanitize_name(&"é".repeat(200));
        assert!(unicode.len() <= MAX_NAME_CHARS);
        assert!(unicode.chars().all(|c| c == 'é'));
    }

    #[test]
    fn test_T_cfg_path_unit_empty_override_sets_nothing() {
        let raw = Overrides {
            config: None,
            port: Some(String::new()),
            name: Some(String::new()),
            server_id: Some(String::new()),
            nic_mbps: Some(String::new()),
        }
        .raw();
        assert_eq!(raw.port, None);
        assert_eq!(raw.name, None);
        assert_eq!(raw.server_id, None);
        assert_eq!(raw.nic_mbps, None);
    }
}
