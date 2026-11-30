use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};

use crate::ui::Ui;

const MP4: &str = "video/mp4";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
}

#[derive(Debug, Clone)]
pub struct Attachment {
    pub path: PathBuf,
    key: PathBuf,
    bytes: Vec<u8>,
    pub mime: &'static str,
    pub kind: Kind,
}

impl Attachment {
    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

pub fn load(paths: &[PathBuf]) -> anyhow::Result<Vec<Attachment>> {
    paths
        .iter()
        .map(|path| {
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let mime = tangled::blobs::sniff(&bytes);
            let kind = match mime {
                MP4 => Kind::Video,
                image if image.starts_with("image/") => Kind::Image,
                other => bail!(
                    "{} is {other}; only images and mp4 videos can be attached",
                    path.display()
                ),
            };
            let key = std::fs::canonicalize(path)
                .with_context(|| format!("reading {}", path.display()))?;
            Ok(Attachment {
                path: path.clone(),
                key,
                bytes,
                mime,
                kind,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Slot { attachment: usize, alt: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pieces: Vec<Piece>,
    pub unattached: Vec<String>,
}

fn options() -> comrak::Options<'static> {
    let mut options = comrak::Options::default();
    options.extension.table = true;
    options.extension.strikethrough = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.footnotes = true;
    options
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

fn alt_of<'a>(node: &'a comrak::nodes::AstNode<'a>) -> String {
    node.descendants()
        .skip(1)
        .filter_map(|child| match &child.data().value {
            comrak::nodes::NodeValue::Text(text) => Some(text.to_string()),
            comrak::nodes::NodeValue::Code(code) => Some(code.literal.clone()),
            _ => None,
        })
        .collect()
}

fn local(url: &str, base: &Path) -> Option<PathBuf> {
    if url.is_empty() || url.starts_with('#') || url.contains(':') {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(url)
        .decode_utf8()
        .ok()?;
    Some(base.join(decoded.as_ref()))
}

pub fn plan(body: &str, attachments: &[Attachment], base: &Path) -> Plan {
    let arena = comrak::Arena::new();
    let root = comrak::parse_document(&arena, body, &options());
    let starts = line_starts(body);
    let mut found = Vec::new();
    let mut unattached = Vec::new();
    for node in root.descendants() {
        let data = node.data();
        let comrak::nodes::NodeValue::Image(link) = &data.value else {
            continue;
        };
        let Some(path) = local(&link.url, base) else {
            continue;
        };
        let key = std::fs::canonicalize(&path).ok();
        let attached = attachments
            .iter()
            .position(|attachment| key.as_ref() == Some(&attachment.key));
        let Some(attachment) = attached else {
            if key.is_some() {
                unattached.push(link.url.clone());
            }
            continue;
        };
        let position = data.sourcepos;
        let start = starts[position.start.line - 1] + position.start.column - 1;
        let end = starts[position.end.line - 1] + position.end.column;
        let alt = Some(alt_of(node))
            .filter(|alt| !alt.trim().is_empty())
            .unwrap_or_else(|| attachments[attachment].name());
        found.push((start, end.min(body.len()), attachment, alt));
    }
    found.sort_by_key(|(start, ..)| *start);

    let mut pieces = Vec::new();
    let mut at = 0;
    for (start, end, attachment, alt) in found {
        pieces.push(Piece::Text(body[at..start].to_owned()));
        pieces.push(Piece::Slot { attachment, alt });
        at = end;
    }
    pieces.push(Piece::Text(body[at..].to_owned()));
    let placed: Vec<usize> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Slot { attachment, .. } => Some(*attachment),
            Piece::Text(_) => None,
        })
        .collect();
    let mut first = body.trim().is_empty();
    for (index, attachment) in attachments.iter().enumerate() {
        if placed.contains(&index) {
            continue;
        }
        if !first {
            pieces.push(Piece::Text("\n\n".to_owned()));
        }
        first = false;
        pieces.push(Piece::Slot {
            attachment: index,
            alt: attachment.name(),
        });
    }
    Plan { pieces, unattached }
}

pub fn hint(ui: &Ui, plan: &Plan) -> anyhow::Result<()> {
    for url in &plan.unattached {
        writeln!(
            ui.hint(),
            "the body shows the local file {url}; add --attach {url} to upload it"
        )?;
    }
    Ok(())
}

pub fn build(
    plan: &Plan,
    attachments: &[Attachment],
    blobs: &[tangled::models::Blob],
) -> tangled::markdown::Markdown {
    plan.pieces.iter().fold(
        tangled::markdown::Markdown::new(),
        |body, piece| match piece {
            Piece::Text(text) => tangled::markdown!("{}{}", body, text),
            Piece::Slot { attachment, alt } => {
                let blob = &blobs[*attachment];
                match attachments[*attachment].kind {
                    Kind::Image => {
                        tangled::markdown!("{}{}", body, tangled::markdown::image(blob, alt))
                    }
                    Kind::Video => tangled::markdown!("{}{}", body, tangled::markdown::video(blob)),
                }
            }
        },
    )
}

pub async fn upload(
    ui: &Ui,
    client: &tangled::Tangled<tangled::Authenticated>,
    repo: &tangled::RepoDid,
    attachments: &[Attachment],
) -> anyhow::Result<Vec<tangled::models::Blob>> {
    let blobs = client.repo(repo).blobs();
    let mut uploaded = Vec::with_capacity(attachments.len());
    for attachment in attachments {
        let blob = blobs
            .upload(attachment.bytes.clone())
            .mime(attachment.mime)
            .send()
            .await
            .with_context(|| format!("uploading {}", attachment.path.display()))?;
        writeln!(
            ui.status(),
            "uploaded {} ({} bytes, {})",
            attachment.path.display(),
            blob.size(),
            blob.mime_type()
        )?;
        uploaded.push(blob);
    }
    Ok(uploaded)
}

pub fn summary(attachments: &[Attachment], blobs: &[tangled::models::Blob]) -> serde_json::Value {
    attachments
        .iter()
        .zip(blobs)
        .map(|(attachment, blob)| {
            serde_json::json!({
                "path": attachment.path.display().to_string(),
                "cid": blob.cid(),
                "mime": blob.mime_type(),
                "size": blob.size(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";
    const MP4_BYTES: &[u8] = b"\0\0\0\x18ftypmp42....";

    fn files(names: &[(&str, &[u8])]) -> (tempfile::TempDir, Vec<Attachment>) {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = names
            .iter()
            .map(|(name, bytes)| {
                let path = dir.path().join(name);
                std::fs::write(&path, bytes).unwrap();
                path
            })
            .collect();
        let attachments = load(&paths).unwrap();
        (dir, attachments)
    }

    fn slots(plan: &Plan) -> Vec<(usize, &str)> {
        plan.pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Slot { attachment, alt } => Some((*attachment, alt.as_str())),
                Piece::Text(_) => None,
            })
            .collect()
    }

    fn texts(plan: &Plan) -> String {
        plan.pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.clone(),
                Piece::Slot { attachment, .. } => format!("<{attachment}>"),
            })
            .collect()
    }

    #[test]
    fn images_in_tables_lists_and_quotes_take_their_file() {
        let (dir, attachments) = files(&[("a.png", PNG), ("b c.png", PNG), ("v.mp4", MP4_BYTES)]);
        let body = "intro ![one](./a.png)\n\n| x | y |\n| --- | --- |\n| ünï | ![two *b*](<b c.png>) |\n\n- item\n  - ![](b%20c.png)\n\n> ![clip](v.mp4)\n";
        let plan = plan(body, &attachments, dir.path());
        assert_eq!(
            texts(&plan),
            "intro <0>\n\n| x | y |\n| --- | --- |\n| ünï | <1> |\n\n- item\n  - <1>\n\n> <2>\n"
        );
        assert_eq!(
            slots(&plan),
            [(0, "one"), (1, "two b"), (1, "b c.png"), (2, "clip")]
        );
        assert!(plan.unattached.is_empty());
    }

    #[test]
    fn code_links_and_urls_are_left_alone() {
        let (dir, attachments) = files(&[("a.png", PNG)]);
        let body = "```\n![](a.png)\n```\n`![](a.png)` [link](a.png) ![](https://x.test/a.png)";
        let plan = plan(body, &attachments, dir.path());
        assert_eq!(texts(&plan), format!("{body}\n\n<0>"));
        assert_eq!(slots(&plan), [(0, "a.png")]);
    }

    #[test]
    fn files_the_body_does_not_show_go_at_the_end() {
        let (dir, attachments) = files(&[("a.png", PNG), ("b.png", PNG)]);
        let shown = plan("see ![](b.png)", &attachments, dir.path());
        assert_eq!(texts(&shown), "see <1>\n\n<0>");
        let empty = plan("", &attachments, dir.path());
        assert_eq!(texts(&empty), "<0>\n\n<1>");
    }

    #[test]
    fn a_local_file_that_is_not_attached_is_kept_and_named() {
        let (dir, attachments) = files(&[("a.png", PNG)]);
        std::fs::write(dir.path().join("other.png"), PNG).unwrap();
        let plan = plan("![](other.png) ![](gone.png)", &attachments, dir.path());
        assert_eq!(plan.unattached, ["other.png"]);
        assert_eq!(texts(&plan), "![](other.png) ![](gone.png)\n\n<0>");
    }

    #[test]
    fn only_images_and_mp4_videos_load() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "plain words").unwrap();
        let error = load(&[text]).unwrap_err().to_string();
        assert!(error.contains("only images and mp4 videos"), "{error}");
        let error = load(&[dir.path().join("missing.png")])
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("reading "), "{error}");
        let (_dir, loaded) = files(&[("v.mp4", MP4_BYTES), ("a.png", PNG)]);
        assert_eq!(loaded[0].kind, Kind::Video);
        assert_eq!(loaded[1].kind, Kind::Image);
    }
}
