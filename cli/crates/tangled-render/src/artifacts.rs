use tangled_template::{CommitId, Object, Value};

use crate::objects::{account, timestamp};

#[derive(Debug, Clone, Default)]
pub struct ArtifactFields {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub commit: String,
    pub bytes: u64,
    pub mime: String,
    pub created: String,
    pub author: String,
    pub author_handle: Option<String>,
    pub url: String,
    pub uri: String,
}

pub fn artifacts(all: &[ArtifactFields]) -> Vec<Value> {
    let commits = CommitId::unique_among(all.iter().map(|fields| fields.commit.as_str()));
    all.iter()
        .zip(commits)
        .map(|(fields, commit)| {
            Value::from(
                Object::new("Artifact", fields.id.clone())
                    .with("id", fields.id.clone())
                    .with("name", fields.name.clone())
                    .with("tag", fields.tags.join(", "))
                    .with("commit", commit)
                    .with("size", size(fields.bytes))
                    .with("bytes", i64::try_from(fields.bytes).unwrap_or(i64::MAX))
                    .with("mime", fields.mime.clone())
                    .with("created", timestamp(&fields.created))
                    .with(
                        "author",
                        account(&fields.author, fields.author_handle.as_deref()),
                    )
                    .with("url", fields.url.clone())
                    .with("at_uri", fields.uri.clone()),
            )
        })
        .collect()
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_read_in_binary_units() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.0 KiB");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(52_428_800), "50.0 MiB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
