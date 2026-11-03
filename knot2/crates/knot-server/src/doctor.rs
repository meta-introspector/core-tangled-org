use std::time::Duration;

pub async fn run(config: &knot_config::Validated) -> anyhow::Result<()> {
    let mut problems = 0;

    // Does knot have at least one crawler?
    if config.crawlers().is_empty() {
        println!("[WARN] no crawlers configured (atproto.crawlers); knot won't request crawls");
    }

    // Is Knot active in configured crawlers?
    let client = reqwest::Client::new();
    let hostname = config.knot_hostname().as_str();
    for crawler in config.crawlers() {
        let url = format!(
            "{}/xrpc/com.atproto.sync.getHostStatus?hostname={hostname}",
            crawler.as_str()
        );
        let response = client
            .get(&url)
            .timeout(Duration::from_secs(30))
            .send()
            .await;
        let (status, body) = match response {
            Ok(response) => (response.status(), response.text().await.unwrap_or_default()),
            Err(error) => {
                println!("[FAIL] {}: {error}", crawler.as_str());
                problems += 1;
                continue;
            }
        };
        let json: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        if !status.is_success() {
            let error = json["error"].as_str().unwrap_or(status.as_str());
            let message = json["message"].as_str().unwrap_or(&body);
            println!("[FAIL] {}: {error}: {message}", crawler.as_str());
            problems += 1;
            continue;
        }
        let host_status = json["status"].as_str().unwrap_or("unknown");
        let tag = if host_status == "active" {
            "[ OK ]"
        } else {
            "[FAIL]"
        };
        if host_status != "active" {
            problems += 1;
        }
        println!(
            "{tag} {}: status={host_status} seq={} repoCount={}",
            crawler.as_str(),
            json["seq"],
            json["accountCount"],
        );
    }

    anyhow::ensure!(problems == 0, "doctor found {problems} problem(s)");
    Ok(())
}
