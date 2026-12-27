//! Typed server configuration.
//!
//! Configuration is read once at startup and validated eagerly: an
//! unusable deployment should fail to boot with a clear message rather
//! than fail later on a user request. Secret-bearing values are wrapped
//! so they cannot be printed by accident.

use std::collections::HashMap;
use std::env;
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// Environment variable names, listed once so `.env.example`, the
/// documentation, and the parser cannot drift apart silently.
pub mod vars {
    pub const DATABASE_URL: &str = "HOMECLOUD_DATABASE_URL";
    pub const DATABASE_MAX_CONNECTIONS: &str = "HOMECLOUD_DATABASE_MAX_CONNECTIONS";
    pub const SCAN_INTERVAL_HOURS: &str = "HOMECLOUD_SCAN_INTERVAL_HOURS";
    pub const LISTEN_ADDR: &str = "HOMECLOUD_LISTEN_ADDR";
    pub const STORAGE_ROOT: &str = "HOMECLOUD_STORAGE_ROOT";
    pub const BACKUP_ROOT: &str = "HOMECLOUD_BACKUP_ROOT";
    pub const ENVIRONMENT: &str = "HOMECLOUD_ENV";
    pub const TRUSTED_ORIGINS: &str = "HOMECLOUD_TRUSTED_ORIGINS";
    pub const PUBLIC_ORIGIN: &str = "HOMECLOUD_PUBLIC_ORIGIN";
    pub const OBJECT_MODEL: &str = "HOMECLOUD_OBJECT_MODEL";
    pub const WEB_ORIGIN: &str = "HOMECLOUD_WEB_ORIGIN";
    pub const ONNXRUNTIME: &str = "HOMECLOUD_ONNXRUNTIME";
    pub const REMOTE_AI_PROVIDER: &str = "HOMECLOUD_REMOTE_AI_PROVIDER";
    pub const REMOTE_AI_KEY: &str = "HOMECLOUD_REMOTE_AI_KEY";
    pub const REMOTE_AI_KEY_FILE: &str = "HOMECLOUD_REMOTE_AI_KEY_FILE";
    pub const REMOTE_AI_MODEL: &str = "HOMECLOUD_REMOTE_AI_MODEL";
    pub const REMOTE_AI_URL: &str = "HOMECLOUD_REMOTE_AI_URL";
}

const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:8080";
const DEFAULT_STORAGE_ROOT: &str = "./data/library";
const DEFAULT_MAX_CONNECTIONS: u32 = 8;
/// Daily: a look at an unchanged library is cheap, and not free on a
/// disk that would otherwise be asleep.
const DEFAULT_SCAN_INTERVAL_HOURS: u64 = 24;
const MAX_SCAN_INTERVAL_HOURS: u64 = 24 * 30;
const MAX_ALLOWED_CONNECTIONS: u32 = 128;

/// Database connection acquisition budget. Bounded so a saturated pool
/// surfaces as a readiness failure instead of an unbounded request stall.
pub const DATABASE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("required configuration `{0}` is missing")]
    Missing(&'static str),
    #[error("configuration `{name}` is invalid: {reason}")]
    Invalid { name: &'static str, reason: String },
}

/// A configuration value that must never reach logs or error output.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Deployment posture. Development relaxes nothing security-relevant; it
/// only changes log formatting and diagnostics verbosity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Environment {
    #[default]
    Development,
    Production,
}

impl Environment {
    pub fn is_production(self) -> bool {
        matches!(self, Environment::Production)
    }
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    /// Connection string, secret because it usually embeds a password.
    pub url: Secret,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

impl DatabaseConfig {
    /// Exposes the connection string for the database driver. Callers
    /// must not log the returned value.
    pub fn database_url(&self) -> &str {
        self.url.expose()
    }
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub listen_addr: SocketAddr,
    pub storage_root: PathBuf,
    /// A folder on another disk to back the server up to. Absent, there is
    /// no backup, and the server says so.
    pub backup_root: Option<PathBuf>,
    pub database: DatabaseConfig,
    pub environment: Environment,
    /// Origins allowed to make state-changing requests in addition to
    /// the server's own. Needed when a reverse proxy rewrites `Host`,
    /// which makes the origin and the host legitimately differ.
    pub trusted_origins: Vec<String>,
    /// The address people reach this deployment at. Passkeys are bound
    /// to it by the WebAuthn specification, so it cannot be inferred
    /// from a request header.
    pub public_origin: Option<String>,
    /// The model photo understanding uses, if the operator installed one.
    /// Absent is the ordinary case: everything else works without it.
    pub object_model: Option<PathBuf>,
    /// Where the ONNX Runtime shared library is, when it is not where the
    /// platform's loader looks.
    pub onnxruntime: Option<PathBuf>,
    /// The web server to fetch pages from, when this server is the one
    /// people reach (ADR 0009). Absent in development, where the web
    /// server is in front.
    pub web_origin: Option<reqwest::Url>,
    /// A remote model the owner's own key pays for, used only to read a
    /// question into search filters (ADR 0008). Absent is the default.
    pub remote_ai: Option<homecloud_ai::remote::RemoteConfig>,
    /// How often the library folder is looked at for files that arrived
    /// without HomeCloud. `None` when the operator turned it off.
    pub scan_interval: Option<Duration>,
}

/// Where configuration values come from. Tests supply a map instead of
/// mutating process environment, which is global and racy under a
/// multi-threaded test runner.
pub trait ConfigSource {
    fn get(&self, name: &str) -> Option<String>;
}

/// Reads the real process environment.
pub struct EnvSource;

impl ConfigSource for EnvSource {
    fn get(&self, name: &str) -> Option<String> {
        env::var(name).ok()
    }
}

impl ConfigSource for HashMap<String, String> {
    fn get(&self, name: &str) -> Option<String> {
        HashMap::get(self, name).cloned()
    }
}

impl ServerConfig {
    /// Reads and validates configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_source(&EnvSource)
    }

    pub fn from_source(source: &impl ConfigSource) -> Result<Self, ConfigError> {
        let database_url = required(source, vars::DATABASE_URL)?;

        let listen_addr = optional(source, vars::LISTEN_ADDR)
            .unwrap_or_else(|| DEFAULT_LISTEN_ADDR.to_owned())
            .parse::<SocketAddr>()
            .map_err(|error| ConfigError::Invalid {
                name: vars::LISTEN_ADDR,
                reason: error.to_string(),
            })?;

        let max_connections = match optional(source, vars::DATABASE_MAX_CONNECTIONS) {
            None => DEFAULT_MAX_CONNECTIONS,
            Some(raw) => {
                let parsed = raw.parse::<u32>().map_err(|error| ConfigError::Invalid {
                    name: vars::DATABASE_MAX_CONNECTIONS,
                    reason: error.to_string(),
                })?;
                if parsed == 0 || parsed > MAX_ALLOWED_CONNECTIONS {
                    return Err(ConfigError::Invalid {
                        name: vars::DATABASE_MAX_CONNECTIONS,
                        reason: format!("must be between 1 and {MAX_ALLOWED_CONNECTIONS}"),
                    });
                }
                parsed
            }
        };

        let scan_hours = match optional(source, vars::SCAN_INTERVAL_HOURS) {
            None => DEFAULT_SCAN_INTERVAL_HOURS,
            Some(raw) => raw
                .parse::<u64>()
                .ok()
                .filter(|hours| *hours <= MAX_SCAN_INTERVAL_HOURS)
                .ok_or_else(|| ConfigError::Invalid {
                    name: vars::SCAN_INTERVAL_HOURS,
                    reason: format!(
                        "must be a number of hours up to {MAX_SCAN_INTERVAL_HOURS}, or 0 to turn it off"
                    ),
                })?,
        };
        let scan_interval = (scan_hours > 0).then(|| Duration::from_secs(scan_hours * 60 * 60));

        let storage_root = PathBuf::from(
            optional(source, vars::STORAGE_ROOT).unwrap_or_else(|| DEFAULT_STORAGE_ROOT.to_owned()),
        );

        let backup_root = optional(source, vars::BACKUP_ROOT).map(PathBuf::from);

        let environment = match optional(source, vars::ENVIRONMENT).as_deref() {
            None => Environment::default(),
            Some("development") => Environment::Development,
            Some("production") => Environment::Production,
            Some(other) => {
                return Err(ConfigError::Invalid {
                    name: vars::ENVIRONMENT,
                    reason: format!("expected `development` or `production`, got `{other}`"),
                })
            }
        };

        let trusted_origins = optional(source, vars::TRUSTED_ORIGINS)
            .map(|raw| {
                raw.split(',')
                    .map(|origin| origin.trim().trim_end_matches('/').to_owned())
                    .filter(|origin| !origin.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let public_origin = optional(source, vars::PUBLIC_ORIGIN)
            .map(|origin| origin.trim_end_matches('/').to_owned());

        let object_model = optional(source, vars::OBJECT_MODEL).map(PathBuf::from);
        let onnxruntime = optional(source, vars::ONNXRUNTIME).map(PathBuf::from);
        let web_origin = optional(source, vars::WEB_ORIGIN)
            .map(|raw| match reqwest::Url::parse(&raw) {
                Ok(url) if url.scheme() == "http" && url.has_host() => Ok(url),
                _ => Err(ConfigError::Invalid {
                    name: vars::WEB_ORIGIN,
                    reason: "expected an address such as http://web:3000".to_owned(),
                }),
            })
            .transpose()?;
        let remote_ai = remote_ai(source)?;

        Ok(Self {
            listen_addr,
            storage_root,
            backup_root,
            trusted_origins,
            public_origin,
            object_model,
            onnxruntime,
            web_origin,
            remote_ai,
            scan_interval,
            database: DatabaseConfig {
                url: Secret(database_url),
                max_connections,
                acquire_timeout: DATABASE_ACQUIRE_TIMEOUT,
            },
            environment,
        })
    }
}

/// The remote question reader, if the operator configured one.
///
/// Validated as strictly as the rest: a key with no provider, or a
/// provider with no key, is a mistake to report at startup rather than a
/// feature that silently never works.
fn remote_ai(
    source: &impl ConfigSource,
) -> Result<Option<homecloud_ai::remote::RemoteConfig>, ConfigError> {
    use homecloud_ai::remote::{
        ApiKey, Provider, RemoteConfig, DEFAULT_ANTHROPIC_MODEL, DEFAULT_ANTHROPIC_URL,
        DEFAULT_OPENAI_URL,
    };

    let key = match optional(source, vars::REMOTE_AI_KEY) {
        Some(key) => Some(key),
        None => match optional(source, vars::REMOTE_AI_KEY_FILE) {
            Some(path) => {
                Some(
                    std::fs::read_to_string(&path).map_err(|error| ConfigError::Invalid {
                        name: vars::REMOTE_AI_KEY_FILE,
                        reason: error.to_string(),
                    })?,
                )
            }
            None => None,
        },
    }
    .and_then(ApiKey::new);

    let Some(raw_provider) = optional(source, vars::REMOTE_AI_PROVIDER) else {
        if key.is_some() || optional(source, vars::REMOTE_AI_MODEL).is_some() {
            return Err(ConfigError::Missing(vars::REMOTE_AI_PROVIDER));
        }
        return Ok(None);
    };
    let provider = Provider::parse(&raw_provider).ok_or_else(|| ConfigError::Invalid {
        name: vars::REMOTE_AI_PROVIDER,
        reason: format!("expected `anthropic` or `openai`, got `{raw_provider}`"),
    })?;

    let explicit_url = optional(source, vars::REMOTE_AI_URL);
    let base_url = explicit_url.clone().unwrap_or_else(|| {
        match provider {
            Provider::Anthropic => DEFAULT_ANTHROPIC_URL,
            Provider::OpenAiCompatible => DEFAULT_OPENAI_URL,
        }
        .to_owned()
    });
    let invalid_url = |reason: String| ConfigError::Invalid {
        name: vars::REMOTE_AI_URL,
        reason,
    };
    let base_url = homecloud_ai::remote::Url::parse(&base_url)
        .map_err(|error| invalid_url(error.to_string()))?;
    if !matches!(base_url.scheme(), "http" | "https") || base_url.host_str().is_none() {
        return Err(invalid_url("must be an http:// or https:// address".into()));
    }
    if !base_url.username().is_empty() || base_url.password().is_some() {
        // Credentials in a URL end up in logs and error messages; the key
        // has its own setting.
        return Err(invalid_url(
            "must not contain a user name or password; use the key setting".into(),
        ));
    }

    let model = match (optional(source, vars::REMOTE_AI_MODEL), provider) {
        (Some(model), _) => model,
        (None, Provider::Anthropic) => DEFAULT_ANTHROPIC_MODEL.to_owned(),
        (None, Provider::OpenAiCompatible) => {
            return Err(ConfigError::Missing(vars::REMOTE_AI_MODEL))
        }
    };

    // A local server (Ollama, LM Studio) may take no key; a hosted
    // provider always does.
    let key_optional = provider == Provider::OpenAiCompatible && explicit_url.is_some();
    if key.is_none() && !key_optional {
        return Err(ConfigError::Missing(vars::REMOTE_AI_KEY));
    }

    Ok(Some(RemoteConfig {
        provider,
        base_url,
        model,
        key,
    }))
}

/// Treats a present-but-blank variable as absent: an empty value in a
/// container environment is nearly always an unset value, and silently
/// accepting it produces a confusing failure much later.
fn optional(source: &impl ConfigSource, name: &str) -> Option<String> {
    source
        .get(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn required(source: &impl ConfigSource, name: &'static str) -> Result<String, ConfigError> {
    optional(source, name).ok_or(ConfigError::Missing(name))
}
