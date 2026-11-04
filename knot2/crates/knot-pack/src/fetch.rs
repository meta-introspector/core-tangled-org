use std::io::Write;

use axum::http::{HeaderMap, HeaderValue, Method, header};
use knot_git::{Filter, Haves, RefRecord, Repo, Wants};
use knot_runtime::{HttpRequest, HttpResponse, HttpTransport, NetworkError};
use knot_types::{HttpStatus, ObjectFormat, Oid, RefName};
use tokio_stream::StreamExt;
use url::Url;

use crate::error::PackError;
use crate::ids::MaxWireBytes;
use crate::pkt;
use crate::{HaveOids, WantOids};

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("upstream url: {0}")]
    Url(String),
    #[error("upstream network: {0}")]
    Network(#[from] NetworkError),
    #[error("upstream returned http status {0}")]
    Status(HttpStatus),
    #[error("upstream protocol: {0}")]
    Protocol(String),
    #[error("upstream reported: {0}")]
    Remote(String),
    #[error("fetched pack exceeds {} bytes", limit.get())]
    PackTooLarge { limit: MaxWireBytes },
    #[error(transparent)]
    Pack(#[from] PackError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamRefs {
    pub object_format: ObjectFormat,
    pub head_symref: Option<RefName>,
    pub head_target: Option<Oid>,
    pub refs: Vec<RefRecord>,
}

impl UpstreamRefs {
    pub fn tips(&self) -> Vec<Oid> {
        let mut tips: Vec<Oid> = self.refs.iter().map(|record| record.target).collect();
        tips.sort_unstable();
        tips.dedup();
        tips
    }

    pub fn find(&self, name: &RefName) -> Option<Oid> {
        self.refs
            .iter()
            .find(|record| record.name == *name)
            .map(|record| record.target)
    }
}

fn protocol(message: impl Into<String>) -> FetchError {
    FetchError::Protocol(message.into())
}

fn endpoint(base: &Url, suffix: &str) -> Result<Url, FetchError> {
    let trimmed = base.as_str().trim_end_matches('/');
    Url::parse(&format!("{trimmed}/{suffix}")).map_err(|error| FetchError::Url(error.to_string()))
}

fn headers_v2(content_type: Option<&'static str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("git-protocol", HeaderValue::from_static("version=2"));
    if let Some(content_type) = content_type {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    }
    headers
}

async fn execute(
    http: &dyn HttpTransport,
    request: HttpRequest,
) -> Result<HttpResponse, FetchError> {
    let response = http.execute(request).await?;
    if !response.status.is_success() {
        return Err(FetchError::Status(HttpStatus::new(
            response.status.as_u16(),
        )));
    }
    Ok(response)
}

pub fn parse_advertisement(body: &[u8]) -> Result<ObjectFormat, FetchError> {
    let lines = pkt::data_payloads_all(body).map_err(|error| protocol(error.to_string()))?;
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| std::str::from_utf8(line).unwrap_or_default().trim_end())
        .collect();
    let has = |name: &str| {
        lines
            .iter()
            .any(|line| *line == name || line.starts_with(&format!("{name}=")))
    };
    if !has("version 2") {
        return Err(protocol("upstream doesn't speak git protocol v2"));
    }
    if !has("ls-refs") || !has("fetch") {
        return Err(protocol("upstream is missing ls-refs or fetch v2 command"));
    }
    lines
        .iter()
        .find_map(|line| line.strip_prefix("object-format="))
        .map_or(Ok(ObjectFormat::SHA1), |token| {
            ObjectFormat::from_capability(token).ok_or_else(|| {
                protocol(format!("upstream advertises unknown object format {token}"))
            })
        })
}

// git refuses non-sha1 unless we echo the format back
fn write_object_format(buf: &mut Vec<u8>, object_format: ObjectFormat) -> Result<(), PackError> {
    if object_format != ObjectFormat::SHA1 {
        pkt::write_data(
            buf,
            format!("object-format={}\n", object_format.capability()).as_bytes(),
        )?;
    }
    Ok(())
}

pub fn ls_refs_request(
    prefixes: &[&str],
    object_format: ObjectFormat,
) -> Result<Vec<u8>, PackError> {
    let mut buf = Vec::new();
    pkt::write_data(&mut buf, b"command=ls-refs\n")?;
    pkt::write_data(&mut buf, b"agent=knot/0\n")?;
    write_object_format(&mut buf, object_format)?;
    pkt::write_delim(&mut buf)?;
    pkt::write_data(&mut buf, b"symrefs\n")?;
    prefixes.iter().try_for_each(|prefix| {
        pkt::write_data(&mut buf, format!("ref-prefix {prefix}\n").as_bytes())
    })?;
    pkt::write_flush(&mut buf)?;
    Ok(buf)
}

pub fn parse_ls_refs(body: &[u8], object_format: ObjectFormat) -> Result<UpstreamRefs, FetchError> {
    let lines = pkt::data_payloads(body).map_err(|error| protocol(error.to_string()))?;
    lines.iter().try_fold(
        UpstreamRefs {
            object_format,
            head_symref: None,
            head_target: None,
            refs: Vec::new(),
        },
        |mut refs, line| {
            let text = std::str::from_utf8(line)
                .map_err(|_| protocol("ref line isn't utf-8"))?
                .trim_end();
            if let Some(message) = text.strip_prefix("ERR ") {
                return Err(FetchError::Remote(message.to_string()));
            }
            let (oid, rest) = text
                .split_once(' ')
                .ok_or_else(|| protocol(format!("malformed ref line: {text}")))?;
            let target =
                Oid::from_hex(oid).map_err(|_| protocol(format!("malformed ref oid: {oid}")))?;
            if target.object_id().kind() != object_format.kind() {
                return Err(protocol(format!(
                    "ref oid {oid} doesn't match advertised object format {}",
                    object_format.capability()
                )));
            }
            let mut attributes = rest.split(' ');
            match attributes.next() {
                Some("HEAD") => {
                    refs.head_target = Some(target);
                    refs.head_symref = attributes
                        .find_map(|attribute| attribute.strip_prefix("symref-target:"))
                        .and_then(|symref| RefName::new(symref).ok());
                }
                Some(name) => {
                    if let Ok(name) = RefName::new(name) {
                        refs.refs.push(RefRecord { name, target });
                    }
                }
                None => return Err(protocol(format!("malformed ref line: {text}"))),
            }
            Ok(refs)
        },
    )
}

pub fn fetch_request(
    wants: &WantOids,
    haves: &HaveOids,
    object_format: ObjectFormat,
) -> Result<Vec<u8>, PackError> {
    let mut buf = Vec::new();
    pkt::write_data(&mut buf, b"command=fetch\n")?;
    pkt::write_data(&mut buf, b"agent=knot/0\n")?;
    write_object_format(&mut buf, object_format)?;
    pkt::write_delim(&mut buf)?;
    pkt::write_data(&mut buf, b"no-progress\n")?;
    pkt::write_data(&mut buf, b"ofs-delta\n")?;
    wants
        .iter()
        .try_for_each(|want| pkt::write_data(&mut buf, format!("want {want}\n").as_bytes()))?;
    haves
        .iter()
        .try_for_each(|have| pkt::write_data(&mut buf, format!("have {have}\n").as_bytes()))?;
    pkt::write_data(&mut buf, b"done\n")?;
    pkt::write_flush(&mut buf)?;
    Ok(buf)
}

pub struct PackDemux {
    pending: Vec<u8>,
    in_packfile: bool,
    written: MaxWireBytes,
    limit: MaxWireBytes,
}

impl PackDemux {
    pub fn new(max_pack_bytes: MaxWireBytes) -> Self {
        Self {
            pending: Vec::new(),
            in_packfile: false,
            written: MaxWireBytes::new(0),
            limit: max_pack_bytes,
        }
    }

    pub fn feed(&mut self, chunk: &[u8], out: &mut dyn Write) -> Result<(), FetchError> {
        self.pending.extend_from_slice(chunk);
        let mut done = 0usize;
        // one sideband payload held outside `self` so the sink can run while
        // the pending buffer is still being drained
        let mut scratch = Vec::new();
        loop {
            let rest = &self.pending[done..];
            if rest.len() < 4 {
                break;
            }
            let line = pkt::frame_len(&rest[..4]).map_err(|error| protocol(error.to_string()))?;
            if line < 4 {
                done += 4;
                continue;
            }
            if rest.len() < line {
                break;
            }
            let payload = &rest[4..line];
            if self.in_packfile {
                match payload.split_first() {
                    Some((1, data)) => {
                        scratch.clear();
                        scratch.extend_from_slice(data);
                        self.admit(&scratch, out)?;
                    }
                    Some((2, _)) => {}
                    Some((3, message)) => {
                        return Err(FetchError::Remote(
                            String::from_utf8_lossy(message).trim_end().to_string(),
                        ));
                    }
                    _ => return Err(protocol("empty sideband frame in packfile section")),
                }
            } else if let Some(message) = payload.strip_prefix(b"ERR ".as_slice()) {
                return Err(FetchError::Remote(
                    String::from_utf8_lossy(message).trim_end().to_string(),
                ));
            } else {
                let line = payload.strip_suffix(b"\n".as_slice()).unwrap_or(payload);
                self.in_packfile |= line == b"packfile";
            }
            done += line;
        }
        self.pending.drain(..done);
        Ok(())
    }

    fn admit(&mut self, data: &[u8], out: &mut dyn Write) -> Result<(), FetchError> {
        let next = self.written.get() + data.len();
        if next > self.limit.get() {
            return Err(FetchError::PackTooLarge { limit: self.limit });
        }
        out.write_all(data)
            .map_err(|error| FetchError::Pack(error.into()))?;
        self.written = MaxWireBytes::new(next);
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), FetchError> {
        if !self.pending.is_empty() {
            return Err(protocol("truncated pkt-line in upstream pack response"));
        }
        if !self.in_packfile {
            return Err(protocol("upstream response has no packfile section"));
        }
        Ok(())
    }
}

pub async fn remote_refs(
    http: &dyn HttpTransport,
    base: &Url,
    prefixes: &[&str],
) -> Result<UpstreamRefs, FetchError> {
    let advertise = endpoint(base, "info/refs?service=git-upload-pack")?;
    let response = execute(
        http,
        HttpRequest {
            method: Method::GET,
            url: advertise,
            headers: headers_v2(None),
            body: None,
        },
    )
    .await?;
    let object_format = parse_advertisement(&response.body)?;

    let upload = endpoint(base, "git-upload-pack")?;
    let response = execute(
        http,
        HttpRequest {
            method: Method::POST,
            url: upload,
            headers: headers_v2(Some("application/x-git-upload-pack-request")),
            body: Some(ls_refs_request(prefixes, object_format)?.into()),
        },
    )
    .await?;
    parse_ls_refs(&response.body, object_format)
}

pub async fn remote_pack(
    http: &dyn HttpTransport,
    base: &Url,
    wants: &WantOids,
    haves: &HaveOids,
    object_format: ObjectFormat,
    max_pack_bytes: MaxWireBytes,
) -> Result<Vec<u8>, FetchError> {
    let mut pack = Vec::new();
    remote_pack_streamed(
        http,
        base,
        wants,
        haves,
        object_format,
        max_pack_bytes,
        &mut pack,
    )
    .await?;
    Ok(pack)
}

#[allow(clippy::too_many_arguments)]
pub async fn remote_pack_streamed<W: Write + Send>(
    http: &dyn HttpTransport,
    base: &Url,
    wants: &WantOids,
    haves: &HaveOids,
    object_format: ObjectFormat,
    max_pack_bytes: MaxWireBytes,
    out: &mut W,
) -> Result<(), FetchError> {
    if wants.is_empty() {
        return Ok(());
    }
    let upload = endpoint(base, "git-upload-pack")?;
    let response = http
        .execute_streamed(HttpRequest {
            method: Method::POST,
            url: upload,
            headers: headers_v2(Some("application/x-git-upload-pack-request")),
            body: Some(fetch_request(wants, haves, object_format)?.into()),
        })
        .await?;
    if !response.status.is_success() {
        return Err(FetchError::Status(HttpStatus::new(
            response.status.as_u16(),
        )));
    }
    let mut body = response.body;
    let mut demux = PackDemux::new(max_pack_bytes);
    while let Some(chunk) = body.try_next().await? {
        demux.feed(&chunk, out)?;
    }
    demux.finish()
}

pub fn local_refs(source: &Repo, prefixes: &[&str]) -> Result<UpstreamRefs, FetchError> {
    let refs = source
        .advertised_refs()
        .map_err(PackError::from)?
        .iter()
        .filter(|record| crate::upload::matches_prefix(record.name.as_str(), prefixes))
        .cloned()
        .collect();
    let head = source.head();
    Ok(UpstreamRefs {
        object_format: source.object_format(),
        head_symref: head.as_ref().map(|head| head.name.head_ref()),
        head_target: head.map(|head| head.target),
        refs,
    })
}

struct BoundedPack<'a> {
    out: &'a mut dyn Write,
    limit: u64,
    written: u64,
    overflowed: bool,
}

impl Write for BoundedPack<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.written + data.len() as u64 > self.limit {
            self.overflowed = true;
            return Err(std::io::Error::other("pack byte limit exceeded"));
        }
        self.out.write_all(data)?;
        self.written += data.len() as u64;
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

pub fn local_pack_to<W: Write>(
    source: &Repo,
    wants: &WantOids,
    haves: &HaveOids,
    max_pack_bytes: MaxWireBytes,
    out: &mut W,
) -> Result<(), FetchError> {
    if wants.is_empty() {
        return Ok(());
    }
    let oids = source
        .select_pack_objects_filtered(
            Wants::new(wants.as_slice()),
            Haves::new(haves.as_slice()),
            Filter::None,
            crate::upload::selection_budget(),
        )
        .map_err(PackError::from)?
        .send;
    let mut out = BoundedPack {
        out,
        limit: max_pack_bytes.get() as u64,
        written: 0,
        overflowed: false,
    };
    match crate::objects::write_pack(
        &source.objects_dir(),
        oids,
        None,
        &mut out,
        source.object_format().kind(),
    ) {
        Ok(()) => Ok(()),
        Err(_) if out.overflowed => Err(FetchError::PackTooLarge {
            limit: max_pack_bytes,
        }),
        Err(error) => Err(FetchError::Pack(error)),
    }
}

pub fn local_pack(
    source: &Repo,
    wants: &WantOids,
    haves: &HaveOids,
    max_pack_bytes: MaxWireBytes,
) -> Result<Vec<u8>, FetchError> {
    let mut buf = Vec::new();
    local_pack_to(source, wants, haves, max_pack_bytes, &mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(buf: &mut Vec<u8>, line: &[u8]) {
        pkt::write_data(buf, line).unwrap();
    }

    #[test]
    fn the_v2_advertisement_parses_to_its_object_format_and_v0_is_refused() {
        let scan = tempfile::tempdir().unwrap();
        let repo = knot_git::Layout::new(scan.path())
            .create(&knot_types::RepoDid::new("did:plc:squid").unwrap())
            .unwrap();
        let v2 = crate::upload::advertise(&repo).unwrap();
        assert_eq!(parse_advertisement(&v2).unwrap(), ObjectFormat::SHA1);

        let advertise = |extra: Option<&str>| {
            let mut buf = Vec::new();
            data(&mut buf, b"version 2\n");
            data(&mut buf, b"ls-refs\n");
            data(&mut buf, b"fetch\n");
            if let Some(extra) = extra {
                data(&mut buf, format!("{extra}\n").as_bytes());
            }
            pkt::write_flush(&mut buf).unwrap();
            parse_advertisement(&buf)
        };
        assert_eq!(
            advertise(Some("object-format=sha256")).unwrap(),
            ObjectFormat::SHA256
        );
        assert_eq!(
            advertise(None).unwrap(),
            ObjectFormat::SHA1,
            "protocol v2 treats an absent object-format as sha1"
        );
        assert!(matches!(
            advertise(Some("object-format=sha3")),
            Err(FetchError::Protocol(_))
        ));

        let mut v0 = Vec::new();
        data(&mut v0, b"# service=git-upload-pack\n");
        pkt::write_flush(&mut v0).unwrap();
        data(
            &mut v0,
            b"95d09f2b10159347eece71399a7e2e907ea3df4f HEAD\0side-band-64k\n",
        );
        pkt::write_flush(&mut v0).unwrap();
        assert!(matches!(
            parse_advertisement(&v0),
            Err(FetchError::Protocol(_))
        ));
    }

    #[test]
    fn ls_refs_lines_parse_with_symref_skip_head_and_enforce_the_object_format() {
        let mut body = Vec::new();
        data(
            &mut body,
            b"95d09f2b10159347eece71399a7e2e907ea3df4f HEAD symref-target:refs/heads/main\n",
        );
        data(
            &mut body,
            b"95d09f2b10159347eece71399a7e2e907ea3df4f refs/heads/main\n",
        );
        pkt::write_flush(&mut body).unwrap();
        let refs = parse_ls_refs(&body, ObjectFormat::SHA1).unwrap();
        assert_eq!(
            refs.head_symref.as_ref().map(RefName::as_str),
            Some("refs/heads/main")
        );
        assert_eq!(
            refs.head_target.map(|oid| oid.to_string()),
            Some("95d09f2b10159347eece71399a7e2e907ea3df4f".to_string())
        );
        assert_eq!(refs.refs.len(), 1);
        assert_eq!(refs.refs[0].name.as_str(), "refs/heads/main");
        assert_eq!(refs.tips().len(), 1);

        let single = |oid: &str| {
            let mut buf = Vec::new();
            data(&mut buf, format!("{oid} refs/heads/main\n").as_bytes());
            pkt::write_flush(&mut buf).unwrap();
            buf
        };
        let sha1 = "95d09f2b10159347eece71399a7e2e907ea3df4f";
        let sha256 = "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";
        assert!(parse_ls_refs(&single(sha256), ObjectFormat::SHA256).is_ok());
        assert!(matches!(
            parse_ls_refs(&single(sha256), ObjectFormat::SHA1),
            Err(FetchError::Protocol(_))
        ));
        assert!(matches!(
            parse_ls_refs(&single(sha1), ObjectFormat::SHA256),
            Err(FetchError::Protocol(_))
        ));
    }

    #[test]
    fn head_target_survives_when_the_server_omits_its_symref() {
        let mut body = Vec::new();
        data(
            &mut body,
            b"95d09f2b10159347eece71399a7e2e907ea3df4f HEAD\n",
        );
        data(
            &mut body,
            b"95d09f2b10159347eece71399a7e2e907ea3df4f refs/heads/master\n",
        );
        pkt::write_flush(&mut body).unwrap();

        let refs = parse_ls_refs(&body, ObjectFormat::SHA1).unwrap();
        assert_eq!(refs.head_symref, None);
        assert_eq!(
            refs.head_target,
            refs.refs.first().map(|record| record.target)
        );
    }

    #[test]
    fn a_malformed_ref_oid_is_a_protocol_error() {
        let mut body = Vec::new();
        data(&mut body, b"zzzz refs/heads/main\n");
        pkt::write_flush(&mut body).unwrap();
        assert!(matches!(
            parse_ls_refs(&body, ObjectFormat::SHA1),
            Err(FetchError::Protocol(_))
        ));
    }

    #[test]
    fn an_err_line_is_surfaced_as_remote() {
        let mut body = Vec::new();
        data(&mut body, b"ERR access denied\n");
        pkt::write_flush(&mut body).unwrap();
        assert!(matches!(
            parse_ls_refs(&body, ObjectFormat::SHA1),
            Err(FetchError::Remote(message)) if message == "access denied"
        ));
    }

    fn fed(body: &[u8], split: usize) -> Result<Vec<u8>, FetchError> {
        let mut demux = PackDemux::new(MaxWireBytes::new(1024));
        let mut pack = Vec::new();
        let (head, tail) = body.split_at(split.min(body.len()));
        demux.feed(head, &mut pack)?;
        demux.feed(tail, &mut pack)?;
        demux.finish()?;
        Ok(pack)
    }

    #[test]
    fn the_packfile_section_demuxes_data_drops_progress_and_survives_split_chunks() {
        let mut body = Vec::new();
        data(&mut body, b"packfile\n");
        data(&mut body, b"\x01PACKDATA");
        data(&mut body, b"\x02counting objects\n");
        data(&mut body, b"\x01MORE");
        pkt::write_flush(&mut body).unwrap();
        for split in [0, 1, 3, 9, body.len()] {
            let pack = fed(&body, split).unwrap();
            assert_eq!(pack, b"PACKDATAMORE", "split at {split}");
        }
    }

    #[test]
    fn a_sideband_error_band_is_remote_and_the_limit_holds() {
        let mut body = Vec::new();
        data(&mut body, b"packfile\n");
        data(&mut body, b"\x03out of disk\n");
        pkt::write_flush(&mut body).unwrap();
        assert!(matches!(
            fed(&body, 0),
            Err(FetchError::Remote(message)) if message == "out of disk"
        ));

        let mut big = Vec::new();
        data(&mut big, b"packfile\n");
        data(&mut big, b"\x01PACKDATA");
        pkt::write_flush(&mut big).unwrap();
        let mut demux = PackDemux::new(MaxWireBytes::new(4));
        let mut pack = Vec::new();
        assert!(matches!(
            demux.feed(&big, &mut pack),
            Err(FetchError::PackTooLarge { limit }) if limit == MaxWireBytes::new(4)
        ));
    }

    #[test]
    fn a_response_without_a_packfile_section_is_refused() {
        let mut body = Vec::new();
        data(&mut body, b"acknowledgments\n");
        data(&mut body, b"NAK\n");
        pkt::write_flush(&mut body).unwrap();
        assert!(matches!(fed(&body, 0), Err(FetchError::Protocol(_))));
    }

    #[test]
    fn a_truncated_pack_response_is_refused_instead_of_silently_accepted() {
        // the trailing pkt-line is cut in half, finish must refuse instead of
        // reporting success over a response it never read to the end
        let mut body = Vec::new();
        data(&mut body, b"packfile\n");
        data(&mut body, b"\x01PACKDATA");
        let mut demux = PackDemux::new(MaxWireBytes::new(1024));
        let mut pack = Vec::new();
        demux.feed(&body[..body.len() - 2], &mut pack).unwrap();
        assert!(matches!(demux.finish(), Err(FetchError::Protocol(_))));
    }

    #[test]
    fn an_err_line_before_the_packfile_section_is_remote() {
        let mut body = Vec::new();
        data(&mut body, b"ERR no such object\n");
        assert!(
            matches!(fed(&body, 0), Err(FetchError::Remote(message)) if message == "no such object")
        );
    }

    #[test]
    fn the_fetch_request_includes_wants_haves_and_done() {
        let want = Oid::from_hex("95d09f2b10159347eece71399a7e2e907ea3df4f").unwrap();
        let have = Oid::from_hex("2222222222222222222222222222222222222222").unwrap();
        let body = fetch_request(
            &WantOids::new(vec![want]),
            &HaveOids::new(vec![have]),
            ObjectFormat::SHA1,
        )
        .unwrap();
        let lines = pkt::data_payloads_all(&body).unwrap();
        let text: Vec<&str> = lines
            .iter()
            .map(|line| std::str::from_utf8(line).unwrap().trim_end())
            .collect();
        assert!(text.contains(&"command=fetch"));
        assert!(text.contains(&"want 95d09f2b10159347eece71399a7e2e907ea3df4f"));
        assert!(text.contains(&"have 2222222222222222222222222222222222222222"));
        assert!(text.contains(&"done"));
        assert!(text.contains(&"no-progress"));
        assert!(!text.iter().any(|line| line.starts_with("object-format=")));
    }

    #[test]
    fn the_requests_repeat_a_non_default_object_format() {
        let want =
            Oid::from_hex("95d09f2b10159347eece71399a7e2e907ea3df4f0123456789abcdef01234567")
                .unwrap();
        let text = |body: &[u8]| -> Vec<String> {
            pkt::data_payloads_all(body)
                .unwrap()
                .iter()
                .map(|line| std::str::from_utf8(line).unwrap().trim_end().to_string())
                .collect()
        };

        let fetch = fetch_request(
            &WantOids::new(vec![want]),
            &HaveOids::default(),
            ObjectFormat::SHA256,
        )
        .unwrap();
        let lines = text(&fetch);
        assert!(lines.contains(&"object-format=sha256".to_string()));
        let capability = lines.iter().position(|line| line == "object-format=sha256");
        let delimiter = lines.iter().position(|line| line.as_str() == "0001");
        assert!(
            capability < delimiter || delimiter.is_none(),
            "the capability belongs in the request header, before the argument section"
        );

        let ls_refs = ls_refs_request(&["refs/heads/"], ObjectFormat::SHA256).unwrap();
        assert!(text(&ls_refs).contains(&"object-format=sha256".to_string()));

        let sha1 = ls_refs_request(&["refs/heads/"], ObjectFormat::SHA1).unwrap();
        assert!(
            !text(&sha1)
                .iter()
                .any(|line| line.starts_with("object-format="))
        );
    }
}
