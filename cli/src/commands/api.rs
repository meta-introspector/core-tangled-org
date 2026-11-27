use std::io::Write as _;

use anyhow::{Context as _, bail};

use crate::cli::{ApiArgs, Global, MethodArg};
use crate::context::Context;

fn fields(raw: &[String]) -> anyhow::Result<Vec<(String, String)>> {
    raw.iter()
        .map(|field| match field.split_once('=') {
            Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
            _ => bail!("`{field}` is not KEY=VALUE"),
        })
        .collect()
}

pub async fn run(context: &Context, global: &Global, args: ApiArgs) -> anyhow::Result<()> {
    let pairs = fields(&args.fields)?;
    let mut url = url::Url::parse(&format!(
        "{}/xrpc/{}",
        tangled::base_url(&global.settings.config.api.appview)?,
        args.nsid
    ))
    .with_context(|| format!("`{}` is not a method name", args.nsid))?;
    let client = context.http.inner();
    let request = match args.method {
        MethodArg::Get => {
            if !pairs.is_empty() {
                url.query_pairs_mut().extend_pairs(&pairs);
            }
            client.get(url)
        }
        MethodArg::Post => {
            let body: serde_json::Map<String, serde_json::Value> = pairs
                .into_iter()
                .map(|(key, value)| {
                    let value =
                        serde_json::from_str(&value).unwrap_or(serde_json::Value::String(value));
                    (key, value)
                })
                .collect();
            client
                .post(url)
                .header(http::header::CONTENT_TYPE, "application/json")
                .body(serde_json::to_vec(&body)?)
        }
    };
    let response = request
        .header(http::header::ACCEPT, "application/json")
        .send()
        .await
        .with_context(|| format!("calling {}", args.nsid))?;
    let status = response.status();
    let text = response.text().await?;
    let printed = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or(text);
    if !status.is_success() {
        bail!("{} returned {status}\n{printed}", args.nsid);
    }
    writeln!(context.ui.stdout(), "{printed}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields() {
        assert_eq!(
            fields(&["subject=did:plc:x".into()]).unwrap(),
            vec![("subject".to_owned(), "did:plc:x".to_owned())]
        );
        assert!(fields(&["nope".into()]).is_err());
    }
}
