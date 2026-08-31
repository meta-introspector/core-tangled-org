use std::path::PathBuf;

pub struct Config {
    pub hydrant_url: String,
    pub db: PathBuf,
    /// argv[1], over the stored cursor
    pub cursor: Option<u64>,
    pub appview_db: Option<PathBuf>,
    pub bsky_avatars: Option<PathBuf>,
    pub merge_bases: Option<PathBuf>,
    pub ping_url: String,
    pub workers: usize,
    pub auto_migrate: bool,
    pub seed: Option<Seed>,
}

pub struct Seed {
    pub pds: Option<Target>,
    pub knot: Option<Target>,
    pub hydrant_admin_url: Option<String>,
    pub pds_workers: usize,
    pub knot_workers: usize,
}

pub struct Target {
    pub url: String,
    pub token: String,
}

impl Config {
    pub fn from_env() -> Self {
        let hydrant_url = var("HYDRANT_URL").unwrap_or("ws://127.0.0.1:3010".to_owned());
        let ping_url = var("SH_ORG_PING_URL").unwrap_or(hydrant_url.clone());
        Self {
            ping_url: http_url(&ping_url),
            hydrant_url,
            db: var("SH_ORG_DB").unwrap_or("sh_org.db".to_owned()).into(),
            cursor: std::env::args().nth(1).and_then(|s| s.parse().ok()),
            appview_db: var("APPVIEW_DB").map(Into::into),
            bsky_avatars: var("BSKY_AVATARS").map(Into::into),
            merge_bases: var("MERGE_BASES").map(Into::into),
            workers: count("SH_ORG_WORKERS"),
            auto_migrate: var("SH_ORG_AUTO_MIGRATE").is_some_and(|v| v == "1"),
            seed: var("SH_ORG_NO_SEED").is_none().then(|| Seed {
                pds: target("SH_ORG_PDS_URL", "http://127.0.0.1:3000", "SH_ORG_PDS_ADMIN_TOKEN"),
                knot: target("SH_ORG_KNOT_URL", "http://127.0.0.1:5555", "SH_ORG_KNOT_ADMIN_TOKEN"),
                hydrant_admin_url: var("SH_ORG_HYDRANT_ADMIN_URL")
                    .map(|url| url.trim_end_matches('/').to_owned()),
                pds_workers: count("SH_ORG_SEED_WORKERS"),
                knot_workers: count("SH_ORG_KNOT_WORKERS"),
            }),
        }
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn count(name: &str) -> usize {
    var(name).and_then(|n| n.parse().ok()).unwrap_or(4)
}

fn target(url: &str, default: &str, token: &str) -> Option<Target> {
    Some(Target {
        token: var(token)?,
        url: var(url)
            .unwrap_or(default.to_owned())
            .trim_end_matches('/')
            .to_owned(),
    })
}

fn http_url(url: &str) -> String {
    let url = match url.split_once("://") {
        Some(("ws", rest)) => format!("http://{rest}"),
        Some(("wss", rest)) => format!("https://{rest}"),
        _ => url.to_owned(),
    };
    url.trim_end_matches('/').to_owned()
}
