use std::process::{Command, Output};

const CONFIG: &str = r#"
did = "did:web:gate.example"
signing_key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="
tranquil_url = "https://tranquil.example"
tranquil_did = "did:web:tranquil.example"
handle_domain = "orgs.test"
deliberi_url = "https://deliberi.example"
deliberi_did = "did:web:deliberi.example"
plc_url = "https://plc.directory"
[log]
format = "json"
filter = "tranquil_gate=debug"
"#;

fn check(config: &str, env: &[(&str, &str)]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, config).unwrap();
    Command::new(env!("CARGO_BIN_EXE_tranquil-gate"))
        .env_clear()
        .args(["--check-config", "--config"])
        .arg(path)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn toml_and_environment_overrides() {
    let output = check(CONFIG, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // An invalid file value must be replaced before validation.
    assert!(
        check(
            &CONFIG.replace("https://tranquil.example", "invalid"),
            &[("GATE_TRANQUIL_URL", "http://127.0.0.1:3000")]
        )
        .status
        .success()
    );
    assert!(
        check(
            &CONFIG.replace("format = \"json\"", "format = \"invalid\""),
            &[("GATE_LOG_FORMAT", "text")]
        )
        .status
        .success()
    );
    assert!(
        check(
            &CONFIG.replace("tranquil_gate=debug", "[invalid"),
            &[("RUST_LOG", "info")]
        )
        .status
        .success()
    );
}

#[test]
fn invalid_configuration_fails_before_listening() {
    for (name, value, message) in [
        ("GATE_BIND", "invalid", "bind"),
        ("GATE_DID", "invalid", "did"),
        (
            "GATE_TRANQUIL_URL",
            "https://example.com?query",
            "tranquil_url",
        ),
        ("GATE_SIGNING_KEY", "AAAA", "signing_key"),
        ("GATE_HANDLE_DOMAIN", "not a domain", "handle_domain"),
        (
            "GATE_HANDLE_PEERS",
            "https://pds.test,https://example.com?query",
            "handle_peers",
        ),
        ("GATE_LOG_FORMAT", "invalid", "log.format"),
        ("RUST_LOG", "[invalid", "log.filter"),
        (
            "GATE_EXTRA_CA_FILE",
            "/nonexistent/gate-ca.pem",
            "No such file",
        ),
    ] {
        let output = check(CONFIG, &[(name, value)]);
        assert!(!output.status.success(), "{name} accepted");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(message), "{name}: {error}");
    }
}

#[test]
fn explicit_missing_file_is_an_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_tranquil-gate"))
        .env_clear()
        .env("GATE_CONFIG", "/nonexistent/gate-config.toml")
        .arg("--check-config")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("gate-config.toml"));
}

#[test]
fn existing_environment_only_configuration_works() {
    let output = check(
        "",
        &[
            ("GATE_DID", "did:web:gate.example"),
            (
                "GATE_SIGNING_KEY",
                "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
            ),
            ("GATE_TRANQUIL_URL", "https://tranquil.example"),
            ("GATE_TRANQUIL_DID", "did:web:tranquil.example"),
            ("GATE_HANDLE_DOMAIN", "orgs.test"),
            (
                "GATE_HANDLE_PEERS",
                "https://pds.test,http://127.0.0.1:3001",
            ),
            ("GATE_DELIBERI_URL", "https://deliberi.example"),
            ("GATE_DELIBERI_DID", "did:web:deliberi.example"),
            ("GATE_PLC_URL", "https://plc.directory"),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
