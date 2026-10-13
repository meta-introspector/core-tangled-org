mod common;

use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream;
use http::{HeaderMap, StatusCode, header};
use tokio_tungstenite::tungstenite;

use knot_capability::Capability;
use knot_index::Resolved;
use knot_types::{AccountDid, Nsid, Oid, RecordCid, RepoDid, RepoName, UnixSeconds};

use knot_xrpc::{ArchiveLimit, ResponseLimit};

use common::{
    World, archive_full, assert_immutable_round_trip, assert_post_rejected, assert_warming,
    commit_file, empty_repo, get, get_error, get_json, get_with_headers, nsid, owner, post_as,
    post_authed, post_json, ref_list, repo_dids, seeded, seeded_feature_branch, sh_git, sh_git_at,
};

#[tokio::test]
async fn the_seeded_read_surface_renders_each_lexicon_shape_once() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("coral").unwrap());
    let head = sh_git(work.path(), &["rev-parse", "HEAD"]);
    let parent = sh_git(work.path(), &["rev-parse", "HEAD~2"]);
    let tagged_commit = sh_git(work.path(), &["rev-parse", "v1.0.0^{commit}"]);

    let tree = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getTree?repo={did}&ref=main"),
    )
    .await;
    let entries = tree["entries"].as_array().unwrap();
    let listed: Vec<&str> = entries
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed, vec!["README.md", "logo.png", "src"]);
    let readme = &entries[0];
    assert_eq!(readme["mode"], "0100644");
    assert_eq!(
        readme["size"].as_i64().unwrap(),
        b"# coral\n\nhello reef\n".len() as i64
    );
    assert_eq!(
        readme["lastCommit"]["hash"].as_str().unwrap(),
        head,
        "README was last touched by the head commit"
    );
    assert_eq!(readme["lastCommit"]["message"], "update readme\n");
    assert_eq!(entries[2]["mode"], "0040000");
    assert_eq!(
        tree["lastCommit"]["hash"].as_str().unwrap(),
        head,
        "the tree's own lastCommit is the newest commit touching any entry"
    );
    assert_eq!(tree["lastCommit"]["author"]["name"], "nel");
    assert_eq!(
        tree["lastCommit"]["author"]["when"],
        "2026-06-01T12:33:00+02:00"
    );

    let sub = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getTree?repo={did}&ref=main&path=src"),
    )
    .await;
    assert_eq!(sub["entries"][0]["name"], "main.rs");
    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getTree?repo={did}&ref=main&path=nope"),
        )
        .await,
        (StatusCode::NOT_FOUND, "PathNotFound".to_string())
    );

    let entry = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getEntry?repo={did}&ref=main&path=README.md"),
    )
    .await;
    assert_eq!(entry["name"], "README.md");
    assert_eq!(entry["mode"], "0100644");
    assert_eq!(
        entry["size"].as_i64().unwrap(),
        b"# coral\n\nhello reef\n".len() as i64
    );
    assert!(
        entry["oid"].as_str().unwrap().len() == 40,
        "the entry's blob oid rides as hex"
    );
    assert_eq!(entry["lastCommit"]["message"], "update readme\n");

    let log = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=main"),
    )
    .await;
    let commits = log["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 4);
    assert!(
        log.get("cursor").is_none() || log["cursor"].is_null(),
        "a page that reaches the oldest commit hands back no cursor"
    );
    let first = &commits[0];
    assert_eq!(first["hash"], head.as_str());
    assert_eq!(first["author"]["name"], "nel");
    assert_eq!(first["author"]["email"], "nel@oyster.cafe");
    assert_eq!(first["author"]["when"], "2026-06-01T12:33:00+02:00");
    assert_eq!(first["committer"]["name"], "nel");
    assert_eq!(first["message"], "update readme\n");
    assert!(first["tree"].as_str().unwrap().len() == 40);
    let second_page = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=main&limit=2"),
    )
    .await;
    let two = second_page["commits"].as_array().unwrap();
    assert_eq!(two.len(), 2);
    assert_eq!(two[0]["hash"], head.as_str());
    let cursor = second_page["cursor"].as_str().unwrap().to_string();
    assert_eq!(
        cursor,
        two[1]["hash"].as_str().unwrap(),
        "the cursor is the commit id of the last commit in the page"
    );
    let rest = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=main&limit=2&cursor={cursor}"),
    )
    .await;
    let older = rest["commits"].as_array().unwrap();
    assert_eq!(older.len(), 2);
    assert_eq!(older[0]["hash"], parent.as_str());

    let branches = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listBranches?repo={did}"),
    )
    .await;
    let listed = branches["branches"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["name"], "main");
    assert_eq!(listed[0]["oid"], head.as_str());
    assert_eq!(listed[0]["message"], "update readme\n");
    assert_eq!(listed[0]["author"]["name"], "nel");
    assert_eq!(listed[0]["committer"]["email"], "nel@oyster.cafe");
    assert_eq!(branches["total"].as_i64(), Some(1));
    assert_eq!(branches["defaultBranch"], "main");
    let branch = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getBranch?repo={did}&name=main"),
    )
    .await;
    assert_eq!(branch["name"], "main");
    assert_eq!(branch["hash"], head.as_str());
    assert_eq!(branch["message"], "update readme\n");
    assert_eq!(branch["author"]["name"], "nel");
    assert_eq!(branch["totalCommits"].as_i64(), Some(4));
    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getBranch?repo={did}&name=mangrove"),
        )
        .await,
        (StatusCode::NOT_FOUND, "BranchNotFound".to_string())
    );

    let tags = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listTags?repo={did}"),
    )
    .await;
    let tag_list = tags["tags"].as_array().unwrap();
    assert_eq!(tag_list.len(), 2);
    assert_eq!(tags["total"].as_i64(), Some(2));
    let annotated = tag_list.iter().find(|tag| tag["name"] == "v1.0.0").unwrap();
    assert_eq!(
        annotated["oid"],
        tagged_commit.as_str(),
        "an annotated tag reports the commit it peels to"
    );
    assert_eq!(annotated["message"], "add logo\n");
    assert_eq!(annotated["author"]["name"], "nel");
    assert_eq!(
        annotated["annotation"]["message"], "release one",
        "the tag's own message rides the annotation"
    );
    assert_eq!(annotated["annotation"]["tagger"]["name"], "nel");
    let lightweight = tag_list
        .iter()
        .find(|tag| tag["name"] == "lightweight")
        .unwrap();
    assert!(lightweight.get("annotation").is_none());
    assert_eq!(lightweight["oid"], tagged_commit.as_str());
    let single = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getTag?repo={did}&tag=v1.0.0"),
    )
    .await;
    assert_eq!(single["name"], "v1.0.0");
    assert_eq!(single["oid"], tagged_commit.as_str());
    assert_eq!(single["annotation"]["message"], "release one");
    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getTag?repo={did}&tag=v9.9.9"),
        )
        .await,
        (StatusCode::NOT_FOUND, "RefNotFound".to_string())
    );

    let (status, headers, body) = get(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=README.md"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/octet-stream",
        "the lexicon pins the blob to raw bytes"
    );
    assert_eq!(
        headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(
        headers.get(header::CONTENT_SECURITY_POLICY).unwrap(),
        "default-src 'none'; style-src 'unsafe-inline'; sandbox"
    );
    assert_eq!(body, "# coral\n\nhello reef\n");
    let etag = headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let mut cached = HeaderMap::new();
    cached.insert(
        header::IF_NONE_MATCH,
        http::HeaderValue::from_str(&etag).unwrap(),
    );
    let (status, _, _) = get_with_headers(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=README.md"),
        cached,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);

    let mut weak = HeaderMap::new();
    weak.insert(
        header::IF_NONE_MATCH,
        http::HeaderValue::from_str(&format!("W/{etag}")).unwrap(),
    );
    let (status, _, _) = get_with_headers(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=README.md"),
        weak,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_MODIFIED,
        "weak validator must revalidate too"
    );

    let logo = get(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=logo.png"),
    )
    .await;
    assert_eq!(logo.0, StatusCode::OK);
    assert!(logo.2.starts_with(b"\x89PNG"));

    let blame = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getBlame?repo={did}&ref=main&path=README.md"),
    )
    .await;
    assert_eq!(blame["commit"], head);
    let blame_commits = blame["commits"].as_array().unwrap();
    let runs = blame["runs"].as_array().unwrap();
    assert_eq!(blame_commits.len(), 2);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["start"], 1);
    assert_eq!(runs[0]["count"], 2);
    let first_sha = runs[0]["commit"].as_str().unwrap();
    let first_commit = blame_commits
        .iter()
        .find(|commit| commit["sha"] == first_sha)
        .unwrap();
    assert_eq!(first_commit["subject"], "first");
    assert_eq!(first_commit["author"]["name"], "nel");
    assert_eq!(runs[1]["start"], 3);
    assert_eq!(runs[1]["count"], 1);
    assert_eq!(runs[1]["commit"], head);
    let head_commit = blame_commits
        .iter()
        .find(|commit| commit["sha"] == head)
        .unwrap();
    assert_eq!(head_commit["subject"], "update readme");
    assert_eq!(head_commit["authoredAt"], "2026-06-01T12:33:00+02:00");

    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=ghost.txt"),
        )
        .await,
        (StatusCode::NOT_FOUND, "FileNotFound".to_string())
    );
}

#[tokio::test]
async fn tree_directory_last_commit_is_the_newest_touching_commit() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("periwinkle").unwrap());
    let work = work.path();
    commit_file(
        work,
        "src/a.rs",
        b"fn a() {}\n",
        "add a",
        "2026-06-01T12:30:00+02:00",
    );
    let older = sh_git(work, &["rev-parse", "HEAD"]);
    commit_file(
        work,
        "src/b.rs",
        b"fn b() {}\n",
        "add b",
        "2026-06-01T12:31:00+02:00",
    );
    let newer = sh_git(work, &["rev-parse", "HEAD"]);
    commit_file(
        work,
        "README.md",
        b"# periwinkle\n",
        "doc",
        "2026-06-01T12:33:00+02:00",
    );
    let head = sh_git(work, &["rev-parse", "HEAD"]);
    sh_git(work, &["push", "-q", &bare, "main"]);

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getTree?repo={did}&ref=main"),
    )
    .await;
    let entries = value["entries"].as_array().unwrap();
    let src = entries
        .iter()
        .find(|entry| entry["name"] == "src")
        .expect("src directory is listed");
    let reported = src["lastCommit"]["hash"].as_str().unwrap();
    assert_eq!(
        reported, newer,
        "the newest commit that touches the subtree is reported, not the oldest"
    );
    assert_ne!(reported, older, "not the first commit that created subtree");
    assert_ne!(
        reported, head,
        "head commit only touched README, never the src subtree"
    );
}

#[tokio::test]
async fn languages_timeout_yields_a_partial_answer_not_an_error() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("scallop").unwrap());
    let head = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    let repo = world.layout.open(&did).unwrap();

    let full =
        knot_langs::analyze(&repo, head, Some(Instant::now() + Duration::from_secs(60))).unwrap();
    assert!(
        full.values().any(|size| size.get() > 0),
        "generous budget detects code"
    );

    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let partial = knot_langs::analyze(&repo, head, Some(expired)).unwrap();
    assert!(
        partial.is_empty(),
        "exhausted budget breaks the walk and returns the partial map gathered so far, never an error"
    );
}

#[tokio::test]
async fn diff_reports_structured_fragments_and_stats() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("whelk").unwrap());
    let head = sh_git(work.path(), &["rev-parse", "HEAD"]);
    let base = sh_git(work.path(), &["rev-parse", "HEAD~1"]);

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getDiff?repo={did}&base={base}&head={head}"),
    )
    .await;
    let stats = &value["stats"];
    assert_eq!(stats["filesChanged"].as_i64(), Some(1));
    assert_eq!(stats["insertions"].as_i64(), Some(1));
    assert_eq!(stats["deletions"].as_i64(), Some(1));
    let diff = &value["diffs"][0];
    assert_eq!(diff["lhsSrc"]["path"], "README.md");
    assert_eq!(diff["rhsSrc"]["path"], "README.md");
    assert_eq!(diff["lhsSrc"]["isBinary"], false);
    assert_eq!(diff["lhsSrc"]["isSubmodule"], false);
    assert!(diff["lhsSrc"]["size"].as_i64().unwrap() > 0);
    assert_eq!(diff["hasSyntacticChanges"], true);
    let hunk = &diff["hunks"][0];
    assert_eq!(hunk["novelLhs"], serde_json::json!([2]));
    assert_eq!(hunk["novelRhs"], serde_json::json!([2]));
    assert_eq!(
        hunk["lines"],
        serde_json::json!([
            { "lhs": 0, "rhs": 0 },
            { "lhs": 1, "rhs": 1 },
            { "lhs": 2 },
            { "rhs": 2 },
        ]),
        "0-based line pairs: context lines first, then one deleted hello and one added hello reef"
    );

    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getDiff?repo={did}&base=nope&head={head}"),
        )
        .await,
        (StatusCode::NOT_FOUND, "RefNotFound".to_string())
    );
}

#[tokio::test]
async fn archive_conditional_and_range_semantics() {
    let world = World::new();
    let (did, _work) = seeded(&world, &RepoName::new("nautilus").unwrap());
    let path = format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=nautilus-main");

    let (status, headers, full) = get(&world, &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/gzip"
    );
    assert_eq!(
        headers
            .get(header::CONTENT_DISPOSITION)
            .unwrap()
            .to_str()
            .unwrap(),
        "attachment; filename=\"nautilus-main.tar.gz\""
    );
    let link = headers.get(header::LINK).unwrap().to_str().unwrap();
    assert!(link.contains("rel=\"immutable\""));
    assert!(link.contains("/xrpc/org.tangled.git.getArchive?"));
    assert!(link.contains("prefix=nautilus-main"));
    assert_eq!(headers.get(header::ACCEPT_RANGES).unwrap(), "bytes");
    let last_modified = headers
        .get(header::LAST_MODIFIED)
        .expect("the archive file's mtime is the commit's time, backing date revalidation")
        .to_str()
        .unwrap()
        .to_string();
    let etag = headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        etag.starts_with('"') && etag.ends_with('"'),
        "a strong etag is quoted"
    );
    assert_eq!(&full[..2], &[0x1f, 0x8b]);

    let mut range = HeaderMap::new();
    range.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    let (status, range_headers, partial) = get_with_headers(&world, &path, range).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range_headers
            .get(header::CONTENT_RANGE)
            .unwrap()
            .to_str()
            .unwrap(),
        format!("bytes 0-3/{}", full.len())
    );
    assert_eq!(
        partial.as_ref(),
        &full[..4],
        "a resumed range regenerates byte for byte"
    );

    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
    let (status, cond_headers, conditional_body) =
        get_with_headers(&world, &path, conditional).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(
        cond_headers.get(header::ETAG).unwrap().to_str().unwrap(),
        etag
    );
    assert!(conditional_body.is_empty(), "a 304 has no body");

    let (status, _) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=p&format=tar.bz2"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let mut etag_match = HeaderMap::new();
    etag_match.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    etag_match.insert(header::IF_RANGE, etag.parse().unwrap());
    let (status, if_range_headers, partial) = get_with_headers(&world, &path, etag_match).await;
    assert_eq!(
        status,
        StatusCode::PARTIAL_CONTENT,
        "a matching content etag resumes the range"
    );
    assert_eq!(
        if_range_headers
            .get(header::CONTENT_RANGE)
            .unwrap()
            .to_str()
            .unwrap(),
        format!("bytes 0-3/{}", full.len())
    );
    assert_eq!(partial.as_ref(), &full[..4]);

    let mut etag_stale = HeaderMap::new();
    etag_stale.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    etag_stale.insert(header::IF_RANGE, "\"0000\"".parse().unwrap());
    let (status, _, body) = get_with_headers(&world, &path, etag_stale).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a stale content etag falls back to the full body"
    );
    assert_eq!(body, full, "the full archive comes back byte for byte");

    let mut weak = HeaderMap::new();
    weak.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    weak.insert(header::IF_RANGE, format!("W/{etag}").parse().unwrap());
    let (status, _, body) = get_with_headers(&world, &path, weak).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a weak validator never serves a range, per strong-comparison rules"
    );
    assert_eq!(body, full);

    let mut date_match = HeaderMap::new();
    date_match.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    date_match.insert(header::IF_RANGE, last_modified.parse().unwrap());
    let (status, date_headers, partial) = get_with_headers(&world, &path, date_match).await;
    assert_eq!(
        status,
        StatusCode::PARTIAL_CONTENT,
        "a date matching the commit-time last-modified resumes the range"
    );
    assert_eq!(
        date_headers
            .get(header::CONTENT_RANGE)
            .unwrap()
            .to_str()
            .unwrap(),
        format!("bytes 0-3/{}", full.len())
    );
    assert_eq!(partial.as_ref(), &full[..4]);

    let mut date_stale = HeaderMap::new();
    date_stale.insert(header::RANGE, "bytes=0-3".parse().unwrap());
    date_stale.insert(
        header::IF_RANGE,
        "Wed, 21 Oct 2015 07:28:00 GMT".parse().unwrap(),
    );
    let (status, _, body) = get_with_headers(&world, &path, date_stale).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a date that doesn't match the commit-time last-modified falls back to the full body"
    );
    assert_eq!(body, full);

    assert_immutable_round_trip(&world, &headers, &full, &etag).await;
}

#[tokio::test]
async fn archive_etag_distinguishes_prefixes_that_share_a_commit() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("scallop").unwrap());
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(work.path(), &["branch", "release", "main"]);
    sh_git(
        work.path(),
        &["push", "-q", bare.to_str().unwrap(), "refs/heads/release"],
    );

    let (main_etag, _main_last_modified, main_body) =
        archive_full(&world, &did, "scallop-main").await;
    let (status, release_headers, release_body) = get(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=release&prefix=scallop-release"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let release_etag = release_headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_ne!(
        main_etag, release_etag,
        "two prefixes over one commit must give different strong etags"
    );
    assert_ne!(
        main_body, release_body,
        "the archives use different top-level directories and differ byte for byte"
    );

    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, main_etag.parse().unwrap());
    let (status, _, _) = get_with_headers(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=release&prefix=scallop-release"),
        conditional,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the main prefix's etag mustn't satisfy a conditional request for the release archive"
    );
}

#[tokio::test]
async fn archive_link_advertises_the_prefix_it_served() {
    let world = World::new();
    let (did, _work) = seeded(&world, &RepoName::new("periwinkle").unwrap());
    let query =
        |suffix: &str| format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main{suffix}");

    assert_eq!(
        get_error(&world, &query("")).await,
        (StatusCode::BAD_REQUEST, "InvalidRequest".to_string()),
        "the lexicon makes prefix a required parameter"
    );

    for (suffix, prefix, filename) in [
        ("&prefix=kelp/uni", "kelp%2Funi", "kelp-uni.tar.gz"),
        ("&prefix=/kelp//./uni/", "kelp%2Funi", "kelp-uni.tar.gz"),
    ] {
        let (status, headers, full) = get(&world, &query(suffix)).await;
        assert_eq!(status, StatusCode::OK);
        let link = headers[header::LINK].to_str().unwrap();
        assert!(
            link.contains(&format!("prefix={prefix}")),
            "the link repeats the cleaned prefix the knot served, percent-encoded: {suffix} gave {link}"
        );
        assert_eq!(
            headers[header::CONTENT_DISPOSITION],
            format!("attachment; filename=\"{filename}\""),
            "the filename follows the prefix with the separator flattened"
        );
        let etag = headers[header::ETAG].to_str().unwrap().to_string();
        assert_immutable_round_trip(&world, &headers, &full, &etag).await;
    }

    for prefix in ["u".repeat(256), "kelp%5Cuni".to_string()] {
        assert_eq!(
            get_error(&world, &query(&format!("&prefix={prefix}"))).await,
            (StatusCode::BAD_REQUEST, "InvalidRequest".to_string()),
            "prefix {prefix}"
        );
    }
}

#[tokio::test]
async fn archive_serves_a_sha256_repo_with_a_stable_etag() {
    let world = World::sha256();
    let (did, _work) = seeded(&world, &RepoName::new("nautilus").unwrap());

    let (status, headers, full) = get(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=nautilus-main"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/gzip"
    );
    assert_eq!(&full[..2], &[0x1f, 0x8b]);
    let etag = headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    assert_immutable_round_trip(&world, &headers, &full, &etag).await;

    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
    let (status, _, body) = get_with_headers(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=nautilus-main"),
        conditional,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_MODIFIED,
        "conditional revalidation works under sha256"
    );
    assert!(body.is_empty());
}

#[tokio::test]
async fn languages_detect_rust_and_markdown_stays_out() {
    let world = World::new();
    let (did, _work) = seeded(&world, &RepoName::new("uni").unwrap());

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listLanguages?repo={did}&ref=main"),
    )
    .await;
    assert_eq!(value["ref"], "main");
    let languages = value["languages"].as_array().unwrap();
    assert_eq!(
        languages.len(),
        1,
        "only Rust counts: markdown is prose, png is binary"
    );
    assert_eq!(languages[0]["name"], "Rust");
    assert_eq!(languages[0]["percentage"].as_i64(), Some(100));
    assert!(languages[0]["size"].as_i64().unwrap() > 0);
    assert_eq!(value["totalFiles"].as_i64(), Some(1));
    assert!(value["totalSize"].as_i64().is_some_and(|total| total > 0));
}

#[tokio::test]
async fn repo_reads_fail_closed_on_unknown_repos_refs_and_params() {
    let world = World::new();
    let (did, _work) = seeded(&world, &RepoName::new("cuttle").unwrap());

    let refs = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}"),
    )
    .await;
    assert_eq!(refs["defaultBranch"]["ref"], "refs/heads/main");

    assert_eq!(
        get_error(
            &world,
            "/xrpc/org.tangled.git.getTree?repo=did:plc:unregistered",
        )
        .await,
        (StatusCode::NOT_FOUND, "RepoNotFound".to_string())
    );
    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=mangrove"),
        )
        .await,
        (StatusCode::NOT_FOUND, "RefNotFound".to_string())
    );
    let (status, error) = get_error(&world, "/xrpc/org.tangled.git.getTree").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        error, "InvalidRequest",
        "a structurally unsound query gets the lexicon error shape instead of the runtime's default plaintext"
    );
}

#[tokio::test]
async fn list_refs_reports_paginates_and_drains() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("whelk").unwrap());
    let head = sh_git(work.path(), &["rev-parse", "HEAD"]);

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}"),
    )
    .await;
    assert_eq!(
        ref_list(&value, "refs"),
        vec![
            "refs/heads/main",
            "refs/tags/lightweight",
            "refs/tags/v1.0.0"
        ]
    );
    let main = value["refs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["ref"] == "refs/heads/main")
        .unwrap();
    assert_eq!(main["sha"], head);
    assert_eq!(value["defaultBranch"]["ref"], "refs/heads/main");
    assert_eq!(value["defaultBranch"]["head"], head);
    assert!(value["cursor"].is_null());

    let first = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}&limit=2"),
    )
    .await;
    assert_eq!(ref_list(&first, "refs").len(), 2);
    let cursor = first["cursor"].as_str().unwrap().to_string();
    let second = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}&limit=2&cursor={cursor}"),
    )
    .await;
    assert_eq!(ref_list(&second, "refs").len(), 1);
    assert!(second["cursor"].is_null());

    let refs = get_json(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listRefs?repo={did}&cursor={}",
            usize::MAX
        ),
    )
    .await;
    assert!(ref_list(&refs, "refs").is_empty());
    assert!(refs["cursor"].is_null());
}

#[tokio::test]
async fn a_hidden_staging_ref_resolves_for_log_reads() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("limpet").unwrap());
    let bare = world.layout.repo_path(&did).unwrap();

    sh_git(work.path(), &["checkout", "-q", "-b", "upstream"]);
    commit_file(
        work.path(),
        "upstream.txt",
        b"upstream\n",
        "upstream moved",
        "2026-06-01T12:50:00+02:00",
    );
    let upstream = sh_git(work.path(), &["rev-parse", "HEAD"]);
    sh_git(
        work.path(),
        &[
            "push",
            "-q",
            bare.to_str().unwrap(),
            "HEAD:refs/hidden/main/main",
        ],
    );
    sh_git(work.path(), &["checkout", "-q", "main"]);
    commit_file(
        work.path(),
        "ours.txt",
        b"ours\n",
        "fork work",
        "2026-06-01T12:55:00+02:00",
    );
    sh_git(
        work.path(),
        &["push", "-q", bare.to_str().unwrap(), "HEAD:refs/heads/main"],
    );

    let log = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=refs/hidden/main/main"),
    )
    .await;
    assert_eq!(
        log["commits"].as_array().unwrap()[0]["hash"],
        upstream,
        "the hidden staging ref resolves for fork comparison reads"
    );

    let (status, _) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref={upstream}"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a raw oid reachable only through the hidden ref mustn't resolve"
    );
}

#[tokio::test]
async fn the_cob_ref_namespace_is_invisible_across_every_read() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("anemone").unwrap());
    let head = sh_git(work.path(), &["rev-parse", "HEAD"]);
    let bare = world.layout.repo_path(&did).unwrap();
    let cob = "refs/cobs/org.tangled.graph.collaborator/x";
    sh_git(bare.as_path(), &["update-ref", cob, &head]);

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}"),
    )
    .await;
    assert!(
        ref_list(&value, "refs")
            .iter()
            .all(|name| !name.starts_with("refs/cobs/")),
        "reserved cob ref leaked into listRefs"
    );

    let w = &world;
    let d = &did;
    let probe_routes: &[(&str, &str)] = &[
        ("org.tangled.git.listCommits", "&ref={cob}"),
        ("org.tangled.git.getTree", "&ref={cob}"),
        ("org.tangled.git.getBlob", "&ref={cob}&path=README.md"),
        ("org.tangled.git.getDiff", "&base={cob}&head={head}"),
        ("org.tangled.git.getArchive", "&ref={cob}&prefix=p"),
        ("org.tangled.git.listLanguages", "&ref={cob}"),
    ];
    stream::iter(probe_routes)
        .for_each(|(route, suffix)| {
            let head = head.clone();
            async move {
                let query = suffix.replace("{cob}", cob).replace("{head}", &head);
                let (status, _) = get_error(w, &format!("/xrpc/{route}?repo={d}&{query}")).await;
                assert_eq!(
                    status,
                    StatusCode::NOT_FOUND,
                    "{route} mustn't resolve reserved cobs ref"
                );
            }
        })
        .await;
    let (status, _) = get_error(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listCommits?repo={did}&ref=cobs/org.tangled.graph.collaborator/x"
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "reserved namespace shorthand mustn't resolve either"
    );

    commit_file(
        work.path(),
        "secret.txt",
        b"hidden\n",
        "secret",
        "2026-06-01T12:40:00+02:00",
    );
    let hidden = sh_git(work.path(), &["rev-parse", "HEAD"]);
    sh_git(
        work.path(),
        &[
            "push",
            "-q",
            bare.to_str().unwrap(),
            "HEAD:refs/cobs/org.tangled.graph.collaborator/secret",
        ],
    );

    let hidden_routes: &[(&str, &str)] = &[
        ("org.tangled.git.listCommits", "&ref={hidden}"),
        ("org.tangled.git.getTree", "&ref={hidden}&path=secret.txt"),
        ("org.tangled.git.getDiff", "&base={head}&head={hidden}"),
        ("org.tangled.git.getArchive", "&ref={hidden}&prefix=p"),
        ("org.tangled.git.listLanguages", "&ref={hidden}"),
    ];
    stream::iter(hidden_routes)
        .for_each(|(route, suffix)| {
            let hidden = hidden.clone();
            let head = head.clone();
            async move {
                let query = suffix.replace("{hidden}", &hidden).replace("{head}", &head);
                let (status, _) = get_error(w, &format!("/xrpc/{route}?repo={d}&{query}")).await;
                assert_eq!(
                    status,
                    StatusCode::NOT_FOUND,
                    "{route} mustn't serve a commit reachable only through cob ref"
                );
            }
        })
        .await;
    let (status, _) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref={hidden}&path=secret.txt"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let still_public = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref={head}"),
    )
    .await;
    assert_eq!(still_public["commits"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn the_list_reads_reject_malformed_paging_params() {
    let world = World::new();
    let (did, _work) = seeded(&world, &RepoName::new("barnacle").unwrap());

    let queries: Vec<String> = vec![
        format!("/xrpc/org.tangled.git.listRefs?repo={did}&limit=abc"),
        format!("/xrpc/org.tangled.git.listRefs?repo={did}&cursor=notanint"),
        format!("/xrpc/org.tangled.git.listBranches?repo={did}&limit=abc"),
    ];
    let w = &world;
    stream::iter(queries.iter())
        .for_each(|query| async move {
            let (status, error) = get_error(w, query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "query {query}");
            assert_eq!(error, "InvalidRequest", "query {query}");
        })
        .await;

    let clamped = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listRefs?repo={did}&limit=5000"),
    )
    .await;
    assert_eq!(
        ref_list(&clamped, "refs").len(),
        3,
        "an oversize limit clamps to the max instead of erroring"
    );
}

#[tokio::test]
async fn list_repos_lists_hosted_repos_with_pagination() {
    let world = World::new();
    let (mussel, _a) = seeded(&world, &RepoName::new("mussel").unwrap());
    let (nautilus, _b) = seeded(&world, &RepoName::new("nautilus").unwrap());
    let (scallop, _c) = seeded(&world, &RepoName::new("scallop").unwrap());
    common::enable_chain(&world, &world.state.knot_repo);
    common::enable_chain(&world, &mussel);
    common::enable_chain(&world, &nautilus);
    common::enable_chain(&world, &scallop);

    let desc = get_json(&world, "/xrpc/com.atproto.sync.listRepos").await;
    let listed = repo_dids(&desc);
    assert_eq!(
        listed[1..],
        vec![
            mussel.as_str().to_string(),
            nautilus.as_str().to_string(),
            scallop.as_str().to_string(),
        ][..],
        "registry order, behind the knot's own account"
    );
    assert_eq!(desc["repos"][0]["did"], world.state.knot_repo.as_str());
    assert_eq!(desc["repos"][1]["active"], true);

    let page = get_json(&world, "/xrpc/com.atproto.sync.listRepos?limit=3").await;
    assert_eq!(page["repos"].as_array().unwrap().len(), 3);
    let cursor = page["cursor"].as_str().unwrap().to_string();
    let rest = get_json(
        &world,
        &format!("/xrpc/com.atproto.sync.listRepos?limit=3&cursor={cursor}"),
    )
    .await;
    assert_eq!(
        repo_dids(&rest),
        vec![scallop.as_str().to_string()],
        "the cursor resumes where the page stopped"
    );
    assert!(rest["cursor"].is_null());
}

#[tokio::test]
async fn every_projection_read_fails_closed_while_warming() {
    let world = World::warming();
    let did = RepoDid::new("did:plc:limpetfixture").unwrap();
    let cases: Vec<(String, Option<&str>)> = vec![
        (
            "/xrpc/com.atproto.sync.listRepos".to_string(),
            Some("ProjectionWarming"),
        ),
        (
            format!("/xrpc/com.atproto.repo.describeRepo?repo={did}"),
            Some("ProjectionWarming"),
        ),
        (
            format!(
                "/xrpc/com.atproto.repo.listRecords?repo={did}&collection=org.tangled.knot.member"
            ),
            Some("ProjectionWarming"),
        ),
    ];
    let w = &world;
    stream::iter(cases.iter())
        .for_each(|(path, expected)| async move {
            assert_warming(w, path, *expected).await;
        })
        .await;
}

#[tokio::test]
async fn branch_tips_render_edge_shapes() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("trochus").unwrap());
    let bare = world.layout.repo_path(&did).unwrap();
    let bare_str = bare.to_str().unwrap().to_string();

    sh_git(work.path(), &["checkout", "-q", "-b", "side", "HEAD~1"]);
    commit_file(
        work.path(),
        "side.txt",
        b"side\n",
        "side work",
        "2026-06-01T12:34:00+02:00",
    );
    sh_git(work.path(), &["checkout", "-q", "main"]);
    sh_git_at(
        work.path(),
        "2026-06-01T12:35:00+02:00",
        &["merge", "-q", "--no-ff", "-m", "merge side", "side"],
    );
    sh_git(work.path(), &["push", "-q", &bare_str, "main"]);
    let merge_tip = sh_git(work.path(), &["rev-parse", "HEAD"]);

    let tag_object = sh_git(work.path(), &["rev-parse", "v1.0.0"]);
    std::fs::write(bare.join("refs/heads/tagtip"), format!("{tag_object}\n")).unwrap();
    let root_commit = sh_git(work.path(), &["rev-list", "--max-parents=0", "HEAD"]);
    std::fs::write(bare.join("refs/heads/roottip"), format!("{root_commit}\n")).unwrap();

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listBranches?repo={did}"),
    )
    .await;
    let branches = value["branches"].as_array().unwrap();
    assert_eq!(branches.len(), 3);
    assert_eq!(value["total"].as_i64(), Some(3));

    let branch = |name: &str| {
        branches
            .iter()
            .find(|branch| branch["name"] == name)
            .unwrap()
    };

    let main = branch("main");
    assert_eq!(
        main["oid"], merge_tip,
        "the merge tip is reported as the branch's oid"
    );
    assert_eq!(main["message"], "merge side\n");
    assert_eq!(main["author"]["name"], "nel");
    assert_eq!(main["committer"]["name"], "nel");

    let root = branch("roottip");
    assert_eq!(root["oid"], root_commit);
    assert_eq!(root["message"], "first\n");

    let tagtip = branch("tagtip");
    assert_eq!(
        tagtip["oid"], tag_object,
        "a non-commit tip still reports the ref's own target"
    );
    assert_eq!(tagtip["message"], "release one");
    assert_eq!(
        tagtip["author"],
        serde_json::json!({
            "name": "",
            "email": "",
            "when": "1970-01-01T00:00:00Z",
        }),
        "a ref pointing past a commit has no identities to cite"
    );
}

#[tokio::test]
async fn a_submodule_path_in_the_tree_is_path_not_found() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("razorclam").unwrap());
    let bare = world
        .layout
        .repo_path(&did)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let head = sh_git(work.path(), &["rev-parse", "HEAD"]);
    sh_git(
        work.path(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},vendor/dep"),
        ],
    );
    sh_git(work.path(), &["commit", "-q", "-m", "add gitlink"]);
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    assert_eq!(
        get_error(
            &world,
            &format!("/xrpc/org.tangled.git.getTree?repo={did}&ref=main&path=vendor/dep"),
        )
        .await,
        (StatusCode::NOT_FOUND, "PathNotFound".to_string())
    );
}

#[tokio::test]
async fn blame_rejects_a_blob_past_its_work_limit() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("whelk").unwrap());
    commit_file(
        work.path(),
        "big.txt",
        &vec![b'a'; 1024 * 1024 + 1],
        "big file",
        "2026-06-01T12:30:00+02:00",
    );
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getBlame?repo={did}&ref=main&path=big.txt"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error, "BlameTooLarge");
}

#[tokio::test]
async fn a_blob_past_the_serving_limit_is_refused_as_blob_too_large() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("auger").unwrap());
    commit_file(
        work.path(),
        "small.txt",
        b"hello\n",
        "small file",
        "2026-06-01T12:30:00+02:00",
    );
    commit_file(
        work.path(),
        "big.bin",
        &vec![0u8; 25 * 1024 * 1024 + 1],
        "big file",
        "2026-06-01T12:31:00+02:00",
    );
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=big.bin"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        error, "BlobTooLarge",
        "twenty five mebibytes is the limit itself, not a bound derived from the response budget"
    );

    let (status, _, body) = get(
        &world,
        &format!("/xrpc/org.tangled.git.getBlob?repo={did}&ref=main&path=small.txt"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "hello\n", "a blob under the limit still serves");
}

#[tokio::test]
async fn blame_accepts_many_short_lines_below_the_byte_limit() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("limpet").unwrap());
    commit_file(
        work.path(),
        "many.txt",
        "x\n".repeat(100_001).as_bytes(),
        "many lines",
        "2026-06-01T12:30:00+02:00",
    );
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    let blame = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getBlame?repo={did}&ref=main&path=many.txt"),
    )
    .await;
    assert_eq!(blame["runs"].as_array().unwrap().len(), 1);
    assert_eq!(blame["runs"][0]["count"], 100_001);
}

#[tokio::test]
async fn blame_rejects_a_large_historical_blob_behind_a_small_target() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("barnacle").unwrap());
    let large = "x\n".repeat(524_289);
    commit_file(
        work.path(),
        "history.txt",
        large.as_bytes(),
        "large ancestor",
        "2026-06-01T12:30:00+02:00",
    );
    commit_file(
        work.path(),
        "history.txt",
        b"x\nsentinel\n",
        "small target",
        "2026-06-01T12:31:00+02:00",
    );
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getBlame?repo={did}&ref=main&path=history.txt"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error, "BlameTooLarge");
}

#[tokio::test]
async fn archive_rejects_traversal_prefixes_and_sanitizes_the_filename() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("cockle").unwrap());
    let bare = world
        .layout
        .repo_path(&did)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=../evil"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error, "InvalidRequest");

    sh_git(work.path(), &["branch", "a\"b"]);
    sh_git(work.path(), &["push", "-q", &bare, "refs/heads/a\"b"]);
    let (status, headers, _) = get(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=a%22b&prefix=cockle"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a quote in the ref name mustn't break the headers"
    );
    let disposition = headers
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(
        disposition, "attachment; filename=\"cockle.tar.gz\"",
        "the filename comes from the caller's prefix, so header quoting stays sound"
    );
}

#[tokio::test]
async fn an_archive_larger_than_the_configured_limit_is_refused() {
    let world = World::with_archive_limit(ArchiveLimit::new(64));
    let (did, _work) = seeded(&world, &RepoName::new("murex").unwrap());

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix=murex"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error, "ArchiveTooLarge");
}

#[tokio::test]
async fn an_oversized_read_response_is_refused() {
    let world = World::with_response_limit(ResponseLimit::new(256));
    let (did, _work) = seeded(&world, &RepoName::new("clam").unwrap());

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.listCommits?repo={did}&ref=main"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error, "RequestTooLarge");

    let (status, error) = get_error(
        &world,
        &format!("/xrpc/org.tangled.git.getBlame?repo={did}&ref=main&path=README.md"),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error, "RequestTooLarge");

    let small = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getBranch?repo={did}&name=main"),
    )
    .await;
    assert_eq!(small["name"], "main");
}

#[tokio::test]
async fn languages_omit_files_with_zero_size() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("topshell").unwrap());
    commit_file(
        work.path(),
        "lib.rs",
        b"",
        "empty rust file",
        "2026-06-01T12:30:00+02:00",
    );
    sh_git(work.path(), &["push", "-q", &bare, "main"]);

    let value = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.listLanguages?repo={did}&ref=main"),
    )
    .await;
    assert_eq!(
        value["languages"],
        serde_json::json!([]),
        "zero-byte file mustn't surface as a language with a NaN percentage"
    );
    assert!(value.get("totalSize").is_none());
    assert!(value.get("totalFiles").is_none());
}

#[tokio::test]
async fn merge_check_reports_clean_and_conflicted_against_a_branch() {
    let world = World::new();
    let (did, main_sha, feature_sha) =
        seeded_feature_branch(&world, &RepoName::new("periwinkle").unwrap());
    common::enable_chain(&world, &did);
    let (ticket, _) = common::create_ticket(&world, &did, "kelp", "a forest").await;
    let (patch, _) = common::create_patch(&world, &did, &ticket, &main_sha, &feature_sha).await;

    let clean = post_json(
        &world,
        "/xrpc/org.tangled.git.mergeCheck",
        serde_json::json!({ "repo": did, "patch": patch, "branch": "main" }),
    )
    .await;
    assert_eq!(clean.0, StatusCode::OK, "mergeCheck failed: {}", clean.1);
    assert_eq!(clean.1["isConflicted"], false);
    assert_eq!(clean.1["conflicts"], serde_json::json!([]));

    // a side branch that also edits reef.txt conflicts with the patch's own edit
    let applied = tempfile::tempdir().unwrap();
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(
        applied.path(),
        &["clone", "-q", bare.to_str().unwrap(), "."],
    );
    sh_git(
        applied.path(),
        &["checkout", "-q", "-b", "side", &main_sha.to_hex()],
    );
    commit_file(
        applied.path(),
        "reef.txt",
        b"someone else got here first\n",
        "side edit",
        "2026-06-01T12:40:00+02:00",
    );
    sh_git(
        applied.path(),
        &["push", "-q", bare.to_str().unwrap(), "refs/heads/side"],
    );

    let conflicted = post_json(
        &world,
        "/xrpc/org.tangled.git.mergeCheck",
        serde_json::json!({ "repo": did, "patch": patch, "branch": "side" }),
    )
    .await;
    assert_eq!(
        conflicted.0,
        StatusCode::OK,
        "mergeCheck reports a conflict, it doesn't error: {}",
        conflicted.1
    );
    assert_eq!(conflicted.1["isConflicted"], true);
    assert_eq!(conflicted.1["conflicts"][0]["filename"], "reef.txt");
    assert_eq!(conflicted.1["message"], "patch can't be applied cleanly");
}

#[tokio::test]
async fn a_binary_patch_round_trips_through_merge_check_and_merge_patch() {
    let world = World::new();
    let (did, main_sha, feature_sha) =
        seeded_feature_branch(&world, &RepoName::new("periwinkle").unwrap());
    common::enable_chain(&world, &did);
    let (ticket, _) = common::create_ticket(&world, &did, "kelp", "a forest").await;
    let (patch, _) = common::create_patch(&world, &did, &ticket, &main_sha, &feature_sha).await;

    let diff = get_json(
        &world,
        &format!("/xrpc/org.tangled.git.getDiff?repo={did}&base={main_sha}&head={feature_sha}"),
    )
    .await;
    let binaries = diff["diffs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| !entry["hasByteChanges"].is_null())
        .map(|entry| {
            [
                entry["lhsSrc"]["path"].as_str().unwrap(),
                entry["rhsSrc"]["path"].as_str().unwrap(),
            ]
            .into_iter()
            .find(|path| !path.is_empty())
            .unwrap()
            .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        binaries,
        ["anchor.bin", "deep water.bin", "pearl.bin", "shell.bin"],
        "the diff lists every entry whose payload is binary"
    );

    let (status, check) = post_json(
        &world,
        "/xrpc/org.tangled.git.mergeCheck",
        serde_json::json!({ "repo": did, "patch": patch, "branch": "main" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mergeCheck failed: {check}");
    assert_eq!(check["isConflicted"], false);

    let (status, merged) = post_as(
        &world,
        &nsid("org.tangled.review.mergePatch"),
        &owner(),
        &knot_types::ServiceDid::new(did.as_str()).unwrap(),
        serde_json::json!({ "repo": did, "patch": patch }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mergePatch failed: {merged}");
    assert_eq!(merged["tip"], feature_sha.to_hex());

    let bare = world.layout.repo_path(&did).unwrap();
    assert_eq!(
        sh_git(&bare, &["rev-parse", "refs/heads/main^{tree}"]),
        sh_git(&bare, &["rev-parse", &format!("{feature_sha}^{{tree}}")]),
        "landing the patch rebuilds the feature tree byte for byte"
    );
    let tree = sh_git(&bare, &["ls-tree", "refs/heads/main"]);
    assert!(
        tree.lines()
            .any(|line| line.starts_with("100755") && line.ends_with("hull.bin")),
        "the exec bit survived the round trip: {tree}"
    );
    assert!(
        !tree.contains("anchor.bin") && tree.contains("deep water.bin"),
        "the patch's delete and add both reached the tree: {tree}"
    );
}

#[tokio::test]
async fn list_records_serves_the_grant_collections() {
    let world = World::administered();
    let member = AccountDid::new("did:plc:limpet").unwrap();
    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    let (status, body) = post_authed(
        &world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        common::grant_body(
            &knot_repo,
            &common::member_collection(),
            &member,
            "1970-01-01T00:16:40Z",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the member offer failed: {body}");

    let members = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection=org.tangled.knot.member",
            common::percent_encode(knot_repo.as_str()),
        ),
    )
    .await;
    let records = members["records"].as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0]["uri"],
        format!("at://{knot_repo}/org.tangled.knot.member/{member}"),
        "the member record is keyed by the offered member's DID"
    );
    assert_eq!(records[0]["value"]["$type"], "org.tangled.knot.member");
    assert!(records[0]["value"]["createdAt"].as_str().is_some());

    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("squid").unwrap());
    let collaborator = AccountDid::new("did:plc:whelk").unwrap();
    let (status, body) = post_as(
        &world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &knot_types::ServiceDid::new(repo.as_str()).unwrap(),
        common::grant_body(
            &repo,
            &common::collaborator_collection(),
            &collaborator,
            "1970-01-01T00:33:20Z",
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the collaborator offer failed: {body}"
    );
    let collaborators = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection=org.tangled.graph.collaborator",
            common::percent_encode(repo.as_str()),
        ),
    )
    .await;
    let records = collaborators["records"].as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0]["uri"],
        format!("at://{repo}/org.tangled.graph.collaborator/{collaborator}"),
        "collaborator records are scoped to their repository"
    );
}

async fn offer_member(world: &World, member: &AccountDid) {
    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    let (status, body) = post_authed(
        world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        common::grant_body(
            &knot_repo,
            &common::member_collection(),
            member,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the member offer failed: {body}");
}

async fn offer_collaborator(world: &World, repo: &RepoDid, collaborator: &AccountDid) {
    let (status, body) = post_as(
        world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &knot_types::ServiceDid::new(repo.as_str()).unwrap(),
        common::grant_body(
            repo,
            &common::collaborator_collection(),
            collaborator,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the collaborator offer failed: {body}"
    );
}

async fn listing(world: &World, repo: &RepoDid, query: &str) -> serde_json::Value {
    get_json(
        world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&{query}",
            common::percent_encode(repo.as_str()),
        ),
    )
    .await
}

fn subjects(page: &serde_json::Value) -> Vec<String> {
    page["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| {
            record["uri"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn the_member_listing_walks_its_cursor_in_rkey_order() {
    let world = World::administered();
    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    let whelk = AccountDid::new("did:plc:whelk").unwrap();
    let limpet = AccountDid::new("did:plc:limpet").unwrap();
    let scallop = AccountDid::new("did:plc:scallop").unwrap();
    offer_member(&world, &whelk).await;
    offer_member(&world, &limpet).await;
    offer_member(&world, &scallop).await;

    let whole = listing(&world, &knot_repo, "collection=org.tangled.knot.member").await;
    assert_eq!(
        subjects(&whole),
        [limpet.as_str(), scallop.as_str(), whelk.as_str()],
        "records are keyed by the member's DID, so the page orders on that key, not on when each grant was added"
    );
    assert!(
        whole["cursor"].is_null(),
        "a page holding every record ends without a cursor"
    );

    let page = listing(
        &world,
        &knot_repo,
        "collection=org.tangled.knot.member&limit=2",
    )
    .await;
    assert_eq!(subjects(&page), [limpet.as_str(), scallop.as_str()]);
    let cursor = page["cursor"].as_str().unwrap();
    let rest = listing(
        &world,
        &knot_repo,
        &format!(
            "collection=org.tangled.knot.member&limit=2&cursor={}",
            common::percent_encode(cursor),
        ),
    )
    .await;
    assert_eq!(
        subjects(&rest),
        [whelk.as_str()],
        "the cursor resumes strictly past the last key it served"
    );
    assert!(rest["cursor"].is_null(), "a drained listing has no cursor");

    let flipped = listing(
        &world,
        &knot_repo,
        "collection=org.tangled.knot.member&reverse=true&limit=2",
    )
    .await;
    assert_eq!(
        subjects(&flipped),
        [whelk.as_str(), scallop.as_str()],
        "reverse turns the page around without breaking the order"
    );
}

#[tokio::test]
async fn the_grant_listings_reject_malformed_params_and_clamp_the_limit() {
    let world = World::administered();
    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    offer_member(&world, &AccountDid::new("did:plc:limpet").unwrap()).await;
    let member_query = format!(
        "/xrpc/com.atproto.repo.listRecords?repo={}&collection=org.tangled.knot.member",
        common::percent_encode(knot_repo.as_str()),
    );

    let malformed = [
        format!("{member_query}&limit=abc"),
        format!("{member_query}&cursor=not%40a%20rkey"),
        format!("{member_query}&reverse=maybe"),
        "/xrpc/com.atproto.repo.listRecords?repo=did:plc:not%20a%20did&collection=org.tangled.knot.member"
            .to_string(),
        format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection=nope",
            common::percent_encode(knot_repo.as_str()),
        ),
    ];
    let w = &world;
    stream::iter(malformed.iter())
        .for_each(|query| async move {
            let (status, error) = get_error(w, query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "query {query}");
            assert_eq!(error, "InvalidRequest", "query {query}");
        })
        .await;

    let clamped = get_json(&world, &format!("{member_query}&limit=5000")).await;
    assert_eq!(
        subjects(&clamped).len(),
        1,
        "an oversize limit clamps to the max instead of erroring"
    );
    let floor = get_json(&world, &format!("{member_query}&limit=0")).await;
    assert_eq!(
        subjects(&floor).len(),
        1,
        "a zero limit clamps up to one record"
    );
}

#[tokio::test]
async fn grant_listings_stay_scoped_to_their_own_account() {
    let world = World::administered();
    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    let member = AccountDid::new("did:plc:limpet").unwrap();
    offer_member(&world, &member).await;
    let (squid, _squid_bare, _squid_work) = empty_repo(&world, &RepoName::new("squid").unwrap());
    let (clam, _clam_bare, _clam_work) = empty_repo(&world, &RepoName::new("clam").unwrap());
    let lyna = AccountDid::new("did:plc:lyna").unwrap();
    let bailey = AccountDid::new("did:plc:bailey").unwrap();
    offer_collaborator(&world, &squid, &lyna).await;
    offer_collaborator(&world, &clam, &bailey).await;

    let members = listing(&world, &knot_repo, "collection=org.tangled.knot.member").await;
    assert_eq!(subjects(&members), [member.as_str()]);
    assert_eq!(
        members["records"][0]["uri"],
        format!("at://{knot_repo}/org.tangled.knot.member/{member}"),
        "member records serve under the knot's own did"
    );
    assert!(
        members["records"][0]["value"]["createdAt"]
            .as_str()
            .is_some(),
        "the grant record keeps its createdAt"
    );

    assert_eq!(
        subjects(&listing(&world, &squid, "collection=org.tangled.graph.collaborator").await),
        [lyna.as_str()]
    );
    assert_eq!(
        subjects(&listing(&world, &clam, "collection=org.tangled.graph.collaborator").await),
        [bailey.as_str()],
        "collaborator records never cross repositories"
    );
    assert_eq!(
        subjects(
            &listing(
                &world,
                &knot_repo,
                "collection=org.tangled.graph.collaborator"
            )
            .await
        ),
        Vec::<String>::new(),
        "the knot account holds no collaborator records"
    );
    assert_eq!(
        subjects(&listing(&world, &squid, "collection=org.tangled.knot.member").await),
        Vec::<String>::new(),
        "a repository holds no member records"
    );
}

#[tokio::test]
async fn a_banned_member_keeps_its_entry_on_the_members_grant_list() {
    let world = World::new();
    world.add_member(
        &AccountDid::new("did:plc:whelk").unwrap(),
        &owner(),
        UnixSeconds::new(1_000),
    );
    world.ban(
        &AccountDid::new("did:plc:whelk").unwrap(),
        UnixSeconds::new(4_000),
    );
    assert_eq!(
        world
            .state
            .index
            .effective_member(&AccountDid::new("did:plc:whelk").unwrap()),
        Resolved::Ready(true),
        "the blocklist runs its own grant list, and a ban doesn't remove whelk's entry on the members grant list"
    );
}

#[tokio::test]
async fn service_metadata_endpoints_answer() {
    let world = World::new();
    let described = get_json(&world, "/xrpc/org.tangled.knot.describeKnot").await;
    assert_eq!(described["version"], "v1.15.0");
    assert_eq!(described["did"], world.state.knot_did.as_str());
    let served = [
        Capability::Tangled1,
        Capability::KnotAcl,
        Capability::RepoDidInput,
        Capability::AtprotoFirehose,
        Capability::RepoTokenMint,
        Capability::SocialWrites,
    ]
    .map(Capability::token);
    assert_eq!(described["capabilities"], serde_json::json!(served));
}

async fn serve_router(world: &World) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = world.router.clone();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    addr
}

fn refused<T>(result: Result<T, tungstenite::Error>) {
    match result {
        Err(tungstenite::Error::Http(response)) => {
            assert_eq!(response.status().as_u16(), 503);
        }
        Err(other) => panic!("expected an http rejection: {other}"),
        Ok(_) => panic!("a subscriber past the limit connected"),
    }
}

#[tokio::test]
async fn a_subscriber_beyond_the_firehose_limit_is_refused() {
    let world = World::new();
    let addr = serve_router(&world).await;
    let saturated: Vec<_> = (0..16u8)
        .map(|octet| {
            world
                .state
                .subscriber_gate
                .try_admit(std::net::IpAddr::V4(std::net::Ipv4Addr::new(
                    10, 0, 0, octet,
                )))
                .expect("distinct peers fill the global limit")
        })
        .collect();
    refused(
        tokio_tungstenite::connect_async(format!(
            "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos"
        ))
        .await,
    );
    drop(saturated);
}

#[tokio::test]
async fn one_peer_opens_four_subscriptions_and_fifth_is_refused() {
    let world = World::new();
    let addr = serve_router(&world).await;
    let subscriptions: Vec<_> = stream::iter(0..4)
        .then(|_| async {
            tokio_tungstenite::connect_async(format!(
                "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos"
            ))
            .await
            .expect("a connection within the per-peer limit is admitted")
            .0
        })
        .collect()
        .await;
    refused(
        tokio_tungstenite::connect_async(format!(
            "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos"
        ))
        .await,
    );
    drop(subscriptions);
}

async fn manifest_of(world: &World, did: &RepoDid) -> (serde_json::Value, RecordCid) {
    let record = get_json(
        world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={}&collection=org.tangled.repo.manifest&rkey=self",
            common::percent_encode(did.as_str()),
        ),
    )
    .await;
    (
        record["value"].clone(),
        common::record_cid_of(&record["cid"]),
    )
}

async fn put_manifest(
    world: &World,
    did: &RepoDid,
    record: serde_json::Value,
    from: &RecordCid,
) -> (StatusCode, serde_json::Value) {
    post_as(
        world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &knot_types::ServiceDid::new(did.as_str()).unwrap(),
        serde_json::json!({
            "repo": did,
            "collection": "org.tangled.repo.manifest",
            "rkey": "self",
            "swapRecord": from.to_string(),
            "record": record,
        }),
    )
    .await
}

#[tokio::test]
async fn the_manifest_moves_the_default_branch_and_rejects_a_missing_one() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (status, created) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": "coral", "defaultBranch": "main" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create failed: {created}");
    let did = RepoDid::new(created["did"].as_str().unwrap()).unwrap();

    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# coral\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(work.path(), &["push", "-q", bare.to_str().unwrap(), "main"]);
    sh_git(work.path(), &["branch", "release", "main"]);
    sh_git(
        work.path(),
        &["push", "-q", bare.to_str().unwrap(), "refs/heads/release"],
    );

    let (mut record, cid) = manifest_of(&world, &did).await;
    assert_eq!(record["defaultBranch"], "main");
    record["defaultBranch"] = serde_json::json!("release");
    let (status, body) = put_manifest(&world, &did, record.clone(), &cid).await;
    assert_eq!(status, StatusCode::OK, "the manifest write failed: {body}");

    let repo = world.layout.open(&did).unwrap();
    assert_eq!(
        repo.default_branch().unwrap().as_str(),
        "refs/heads/release",
        "the default head moved to the branch the manifest declared"
    );

    let (mut record, cid) = manifest_of(&world, &did).await;
    record["defaultBranch"] = serde_json::json!("ghost");
    let (status, body) = put_manifest(&world, &did, record, &cid).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a defaultBranch pointing at a branch the repo lacks: {body}"
    );
}

#[tokio::test]
async fn delete_branch_removes_a_non_default_branch_then_reports_it_gone() {
    let world = World::new();
    let (did, work) = seeded(&world, &RepoName::new("kelp").unwrap());
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(work.path(), &["branch", "feature", "main"]);
    sh_git(
        work.path(),
        &["push", "-q", bare.to_str().unwrap(), "refs/heads/feature"],
    );

    let (status, _) = post_authed(
        &world,
        &nsid("org.tangled.git.deleteBranch"),
        &owner(),
        serde_json::json!({ "repo": did, "branch": "feature" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = post_authed(
        &world,
        &nsid("org.tangled.git.deleteBranch"),
        &owner(),
        serde_json::json!({ "repo": did, "branch": "feature" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "second delete: {body}");
}

#[tokio::test]
async fn bad_post_bodies_are_invalid_request() {
    let world = World::new();
    let (_kelp, _wk) = seeded(&world, &RepoName::new("kelp").unwrap());
    let (_barnacle, _wb) = seeded(&world, &RepoName::new("barnacle").unwrap());

    let cases: &[(Nsid, serde_json::Value)] = &[
        (
            nsid("org.tangled.git.deleteBranch"),
            serde_json::json!({
                "repo": "did:plc:kelpfixture",
                "branch": "bad branch",
            }),
        ),
        (
            nsid("org.tangled.repo.forkSync"),
            serde_json::json!({ "repo": "did:plc:barnaclefixture", "branch": "bad branch" }),
        ),
    ];
    let w = &world;
    stream::iter(cases)
        .for_each(|(method, value)| async move {
            assert_post_rejected(w, method, &owner(), value.clone()).await;
        })
        .await;
}

#[tokio::test]
async fn create_mints_a_did_plc_repo_with_the_requested_default_branch() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (status, body) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": "squid", "defaultBranch": "trunk" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create failed: {body}");
    let repo_did = body["did"].as_str().unwrap();
    assert!(
        repo_did.starts_with("did:plc:"),
        "minted a did:plc: {repo_did}"
    );
    let did = RepoDid::new(repo_did).unwrap();
    let repo = world.layout.open(&did).unwrap();
    assert_eq!(
        repo.default_branch().unwrap().as_str(),
        "refs/heads/trunk",
        "the requested default branch became HEAD"
    );
}
