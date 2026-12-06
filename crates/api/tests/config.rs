//! Configuration is a security boundary: it decides where files are read
//! from, what the server binds to, and which secrets exist. These tests
//! pin the behaviour a misconfigured deployment must produce.

use std::collections::HashMap;

use homecloud_api::config::{vars, ConfigError, Environment, ServerConfig};

fn source(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn minimal() -> HashMap<String, String> {
    source(&[(
        vars::DATABASE_URL,
        "postgres://homecloud@127.0.0.1:5432/homecloud",
    )])
}

#[test]
fn missing_database_url_is_rejected() {
    let error =
        ServerConfig::from_source(&source(&[])).expect_err("must not start without a database");

    assert_eq!(error, ConfigError::Missing(vars::DATABASE_URL));
}

#[test]
fn blank_database_url_is_treated_as_missing() {
    let error = ServerConfig::from_source(&source(&[(vars::DATABASE_URL, "   ")]))
        .expect_err("blank is not a value");

    assert_eq!(error, ConfigError::Missing(vars::DATABASE_URL));
}

#[test]
fn invalid_listen_address_is_rejected() {
    let mut env = minimal();
    env.insert(vars::LISTEN_ADDR.to_owned(), "not-an-address".to_owned());

    let error = ServerConfig::from_source(&env).expect_err("address must parse");

    assert!(matches!(error, ConfigError::Invalid { name, .. } if name == vars::LISTEN_ADDR));
}

#[test]
fn defaults_are_safe() {
    let config = ServerConfig::from_source(&minimal()).expect("minimal config is valid");

    // Loopback by default: exposure to a network is an explicit decision.
    assert!(config.listen_addr.ip().is_loopback());
    assert_eq!(config.environment, Environment::Development);
    assert!(config.database.max_connections > 0);
    assert!(!config.database.acquire_timeout.is_zero());
}

#[test]
fn connection_pool_bounds_are_enforced() {
    for invalid in ["0", "1000"] {
        let mut env = minimal();
        env.insert(
            vars::DATABASE_MAX_CONNECTIONS.to_owned(),
            invalid.to_owned(),
        );

        let error = ServerConfig::from_source(&env).expect_err("pool size must be bounded");

        assert!(
            matches!(error, ConfigError::Invalid { name, .. } if name == vars::DATABASE_MAX_CONNECTIONS)
        );
    }
}

#[test]
fn unknown_environment_is_rejected() {
    let mut env = minimal();
    env.insert(vars::ENVIRONMENT.to_owned(), "staging".to_owned());

    assert!(ServerConfig::from_source(&env).is_err());
}

#[test]
fn production_environment_is_recognised() {
    let mut env = minimal();
    env.insert(vars::ENVIRONMENT.to_owned(), "production".to_owned());

    let config = ServerConfig::from_source(&env).expect("valid config");

    assert!(config.environment.is_production());
}

#[test]
fn debug_output_never_contains_the_database_password() {
    let mut env = minimal();
    env.insert(
        vars::DATABASE_URL.to_owned(),
        "postgres://homecloud:sup3r-s3cret@db:5432/homecloud".to_owned(),
    );

    let config = ServerConfig::from_source(&env).expect("valid config");
    let rendered = format!("{config:?}");

    assert!(
        !rendered.contains("sup3r-s3cret"),
        "secret leaked: {rendered}"
    );
    assert!(rendered.contains("redacted"));
    assert_eq!(
        config.database.url.expose(),
        "postgres://homecloud:sup3r-s3cret@db:5432/homecloud"
    );
}

#[test]
fn photo_understanding_is_absent_unless_a_model_is_configured() {
    let config = ServerConfig::from_source(&minimal()).expect("valid config");

    assert_eq!(config.object_model, None);
    assert_eq!(config.onnxruntime, None);
}

#[test]
fn the_object_model_and_its_runtime_are_read_as_paths() {
    let mut env = minimal();
    env.insert(
        vars::OBJECT_MODEL.to_owned(),
        "/opt/homecloud/models/yolox_s.onnx".to_owned(),
    );
    env.insert(
        vars::ONNXRUNTIME.to_owned(),
        " /opt/onnxruntime/lib/libonnxruntime.so ".to_owned(),
    );

    let config = ServerConfig::from_source(&env).expect("valid config");

    assert_eq!(
        config.object_model.as_deref(),
        Some(std::path::Path::new("/opt/homecloud/models/yolox_s.onnx"))
    );
    assert_eq!(
        config.onnxruntime.as_deref(),
        Some(std::path::Path::new(
            "/opt/onnxruntime/lib/libonnxruntime.so"
        ))
    );
}

#[test]
fn a_blank_model_path_is_no_model() {
    let mut env = minimal();
    env.insert(vars::OBJECT_MODEL.to_owned(), "   ".to_owned());

    let config = ServerConfig::from_source(&env).expect("valid config");

    assert_eq!(config.object_model, None);
}

// Bring-your-own-key question reading (ADR 0008).

#[test]
fn no_remote_provider_is_the_default() {
    let config = ServerConfig::from_source(&minimal()).expect("valid config");
    assert!(config.remote_ai.is_none());
}

#[test]
fn anthropic_needs_only_a_key() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "anthropic".into());
    env.insert(vars::REMOTE_AI_KEY.into(), "sk-ant-secret-value".into());

    let config = ServerConfig::from_source(&env).expect("valid config");
    let remote = config.remote_ai.expect("configured");

    assert_eq!(remote.provider, homecloud_ai::remote::Provider::Anthropic);
    assert_eq!(remote.model, "claude-opus-5-5");
    assert_eq!(remote.base_url.as_str(), "https://api.anthropic.com/");
    assert!(
        !format!("{remote:?}").contains("sk-ant-secret-value"),
        "the key must never print"
    );
}

#[test]
fn anthropic_without_a_key_refuses_to_start() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "anthropic".into());

    let error = ServerConfig::from_source(&env).expect_err("a key is required");
    assert_eq!(error, ConfigError::Missing(vars::REMOTE_AI_KEY));
}

#[test]
fn a_key_without_a_provider_is_a_mistake_not_a_guess() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_KEY.into(), "sk-something".into());

    let error = ServerConfig::from_source(&env).expect_err("which provider?");
    assert_eq!(error, ConfigError::Missing(vars::REMOTE_AI_PROVIDER));
}

#[test]
fn the_key_can_come_from_a_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    std::fs::write(&file, "sk-from-file\n").unwrap();

    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "anthropic".into());
    env.insert(
        vars::REMOTE_AI_KEY_FILE.into(),
        file.to_string_lossy().into_owned(),
    );

    assert!(ServerConfig::from_source(&env)
        .expect("valid")
        .remote_ai
        .is_some());
}

#[test]
fn an_openai_compatible_provider_must_name_its_model() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "openai".into());
    env.insert(vars::REMOTE_AI_KEY.into(), "sk-openai".into());

    let error = ServerConfig::from_source(&env).expect_err("model required");
    assert_eq!(error, ConfigError::Missing(vars::REMOTE_AI_MODEL));
}

#[test]
fn a_local_server_needs_no_key() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "openai".into());
    env.insert(vars::REMOTE_AI_URL.into(), "http://ollama:11434/v1".into());
    env.insert(vars::REMOTE_AI_MODEL.into(), "llama3.2".into());

    let remote = ServerConfig::from_source(&env)
        .expect("valid")
        .remote_ai
        .expect("configured");
    assert_eq!(remote.base_url.host_str(), Some("ollama"));
    assert!(remote.key.is_none());
}

#[test]
fn openai_itself_still_needs_a_key() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "openai".into());
    env.insert(vars::REMOTE_AI_MODEL.into(), "gpt-test".into());

    assert_eq!(
        ServerConfig::from_source(&env).expect_err("key required"),
        ConfigError::Missing(vars::REMOTE_AI_KEY)
    );
}

#[test]
fn provider_addresses_are_web_addresses_only() {
    for bad in [
        "ftp://example.com",
        "not a url",
        "https://user:pass@example.com",
    ] {
        let mut env = minimal();
        env.insert(vars::REMOTE_AI_PROVIDER.into(), "anthropic".into());
        env.insert(vars::REMOTE_AI_KEY.into(), "sk".into());
        env.insert(vars::REMOTE_AI_URL.into(), bad.into());
        assert!(
            matches!(
                ServerConfig::from_source(&env),
                Err(ConfigError::Invalid { .. })
            ),
            "{bad}"
        );
    }
}

#[test]
fn an_unknown_provider_is_rejected() {
    let mut env = minimal();
    env.insert(vars::REMOTE_AI_PROVIDER.into(), "gemini".into());
    env.insert(vars::REMOTE_AI_KEY.into(), "k".into());
    assert!(matches!(
        ServerConfig::from_source(&env),
        Err(ConfigError::Invalid { .. })
    ));
}
