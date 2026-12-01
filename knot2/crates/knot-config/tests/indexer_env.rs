use confique::Config;
use knot_config::KnotConfig;

#[test]
fn knot_configuration_loads_indexer_ttls_from_the_environment() {
    const CHILD: &str = "KNOT_CONFIG_INDEXERS_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let config = KnotConfig::builder().env().load().unwrap();
        let indexers = config.indexers().unwrap();
        let mut actual = indexers.iter();
        for (did, ttl) in [
            ("did:web:bobbin.example", Some(604_800)),
            ("did:web:other.example", None),
        ] {
            let indexer = actual.next().expect("configured indexer is missing");
            assert_eq!(indexer.did().as_str(), did);
            assert_eq!(indexer.lxm()[0].as_str(), "com.atproto.sync.getRepo");
            assert_eq!(indexer.ttl().map(|ttl| ttl.as_secs()), ttl);
        }
        assert!(actual.next().is_none());
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "knot_configuration_loads_indexer_ttls_from_the_environment",
        ])
        .env_clear()
        .env(CHILD, "1")
        .env("KNOT_HOSTNAME", "knot.example")
        .env("KNOT_ADMINS", "did:plc:admin")
        .env("KNOT_SSH_HOST_KEY_FILE", "/absolute/host-key")
        .env("KNOT_SCAN_PATH", "/absolute/repos")
        .env("KNOT_SEALED_KEY_FILE", "/absolute/sealed-keys")
        .env("KNOT_MASTER_KEY_ENV", "KNOT_MASTER_KEY")
        .env("KNOT_CONTACT_EMAIL", "admin@knot.example")
        .env("KNOT_PLC_DIRECTORY", "https://plc.example")
        .env("KNOT_LFS_STORE_PATH", "/absolute/lfs")
        .env(
            "KNOT_SYNC_INDEXERS",
            r#"[
            { "did": "did:web:bobbin.example", "lxm": ["com.atproto.sync.getRepo"], "ttl": 604800 },
            { "did": "did:web:other.example", "lxm": ["com.atproto.sync.getRepo"] }
        ]"#,
        )
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("1 passed; 0 failed"),
        "{stdout}\n{stderr}"
    );
}
