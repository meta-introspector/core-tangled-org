use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use knot_git::{
    EntryKind, Identity, Layout, NewCommit, RefUpdate, Repo, StagedAction, StagedChange,
};
use knot_pack::{PackError, PackLimits, RepoLookup, RepoResolver, RepoTarget, ingest_pack};
use knot_types::{
    AuthorName, BranchName, Email, ObjectCount, ObjectFormat, Oid, RefName, RepoDid, UnixSeconds,
};
use tempfile::TempDir;
use tower::ServiceExt;

mod common;
use common::pkt;

fn serve_dids() -> Arc<dyn RepoResolver> {
    Arc::new(
        |target: &RepoTarget, _viewer: &knot_acl::Viewer| match target {
            RepoTarget::Did(did) => RepoLookup::Hosted(knot_acl::ReadGrant::internal(did.clone())),
            RepoTarget::OwnerPath(_, _) => RepoLookup::Unhosted,
        },
    )
}

fn commit_blob(repo: &Repo, path: &str, content: &[u8], parents: Vec<Oid>) -> Oid {
    let base = Oid::from(gix::ObjectId::empty_tree(repo.object_format().kind()));
    let id = Identity {
        name: AuthorName::new("nel"),
        email: Email::new("nel@oyster.cafe"),
        time: UnixSeconds::new(1_700_000_000),
        offset_seconds: 0,
    };
    let tree = repo
        .write_staged_tree(
            base,
            &[StagedChange {
                path: knot_types::RepoPath::new(path).unwrap(),
                action: StagedAction::Put {
                    content: content.to_vec(),
                    kind: EntryKind::Blob,
                },
            }],
        )
        .unwrap();
    repo.write_commit(&NewCommit {
        tree,
        parents,
        author: id.clone(),
        committer: id,
        message: "c".to_string(),
        extra_headers: Vec::new(),
    })
    .unwrap()
}

fn create_ref(repo: &Repo, name: &str, new: Oid) {
    repo.update_ref(&RefUpdate::Create {
        name: RefName::new(name).unwrap(),
        new,
    })
    .unwrap();
}

fn seed(format: ObjectFormat) -> (TempDir, Layout, RepoDid, Oid) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("scan"))
        .with_object_format(format)
        .with_default_branch(BranchName::new("main").unwrap());
    let did = RepoDid::new("did:plc:squid").unwrap();
    let repo = layout.create(&did).unwrap();
    let tip = commit_blob(&repo, "reef.txt", b"kelp forest\n", Vec::new());
    create_ref(&repo, "refs/heads/main", tip);
    (dir, layout, did, tip)
}

fn v2_fetch_body(tip: Oid, server_option: bool) -> Vec<u8> {
    let mut body = pkt(b"command=fetch\n");
    body.extend_from_slice(b"0001");
    body.extend(pkt(format!("want {tip}\n").as_bytes()));
    if server_option {
        body.extend(pkt(b"server-option=ci-skip\n"));
    }
    body.extend(pkt(b"done\n"));
    body.extend_from_slice(b"0000");
    body
}

async fn post(router: &Router, did: &str, body: Vec<u8>) -> axum::http::Response<Body> {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/{did}/git-upload-pack"))
        .header("git-protocol", "version=2")
        .header(
            header::CONTENT_TYPE,
            "application/x-git-upload-pack-request",
        )
        .body(Body::from(body))
        .unwrap();
    router.clone().oneshot(request).await.unwrap()
}

async fn post_upload(router: &Router, did: &str, body: Vec<u8>) -> Vec<u8> {
    let response = post(router, did, body).await;
    assert_eq!(response.status(), StatusCode::OK);
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

fn hide_secret_ref(repo: &Repo) {
    let path = repo.git().git_dir().join("config");
    let mut config = std::fs::read_to_string(&path).unwrap();
    config.push_str("\n[uploadpack]\n\thideRefs = refs/heads/secret\n");
    std::fs::write(&path, config).unwrap();
}

fn refused(result: Result<Vec<u8>, PackError>) -> bool {
    matches!(result, Err(PackError::Protocol(_)))
}

#[test]
fn the_v2_advertisement_offers_server_option_and_a_fetch_using_it_is_served() {
    [ObjectFormat::SHA1, ObjectFormat::SHA256]
        .into_iter()
        .for_each(|format| {
            let (_dir, layout, did, tip) = seed(format);
            let repo = layout.open(&did).unwrap();
            let advert = knot_pack::advertise_upload(&repo).unwrap();
            assert!(
                String::from_utf8_lossy(&advert).contains("server-option"),
                "{format:?} advert"
            );
            let served = knot_pack::upload_pack(&repo, &v2_fetch_body(tip, true)).unwrap();
            assert!(
                String::from_utf8_lossy(&served).contains("packfile"),
                "{format:?} server-option fetch"
            );
        });
}

#[test]
fn upload_pack_serves_cob_tips_and_doesnt_allow_malformed_unreachable_hidden_or_checkpoint_wants() {
    let (dir, layout, did, tip) = seed(ObjectFormat::SHA1);
    let repo = layout.open(&did).unwrap();

    let dangling = commit_blob(&repo, "dangle.txt", b"dangling\n", Vec::new());
    assert!(
        refused(knot_pack::upload_pack(
            &repo,
            &v2_fetch_body(dangling, false)
        )),
        "unreachable want"
    );

    let mut malformed = pkt(b"command=fetch\n");
    malformed.extend_from_slice(b"0001");
    malformed.extend(pkt(b"want not-a-valid-object-id\n"));
    malformed.extend(pkt(b"done\n"));
    malformed.extend_from_slice(b"0000");
    assert!(
        refused(knot_pack::upload_pack(&repo, &malformed)),
        "malformed want line"
    );

    let writer = layout.open(&did).unwrap();
    let secret = commit_blob(&writer, "secret.txt", b"hidden\n", vec![tip]);
    create_ref(&writer, "refs/heads/secret", secret);
    hide_secret_ref(&writer);

    let repo = layout.open(&did).unwrap();
    let named = |scope| {
        repo.advertised_refs_for(scope)
            .unwrap()
            .iter()
            .any(|record| record.name.as_str() == "refs/heads/secret")
    };
    assert!(
        named(knot_git::AdvertScope::Receive),
        "hidden ref still public on receive advert"
    );
    assert!(
        !named(knot_git::AdvertScope::Upload),
        "hideRefs strips it from upload advert"
    );
    assert!(
        refused(knot_pack::upload_pack(&repo, &v2_fetch_body(secret, false))),
        "upload-hidden ref by oid"
    );

    let writer = layout.open(&did).unwrap();
    let cob_tip = commit_blob(&writer, "cob.txt", b"grumble\n", vec![tip]);
    create_ref(
        &writer,
        "refs/cobs/org.tangled.graph.collaborator/x",
        cob_tip,
    );
    let checkpoint = commit_blob(&writer, "checkpoint.txt", b"checkpoint\n", vec![tip]);
    create_ref(
        &writer,
        "refs/cob-checkpoints/org.tangled.knot.member/x",
        checkpoint,
    );

    let repo = layout.open(&did).unwrap();
    let served = knot_pack::upload_pack(&repo, &v2_fetch_body(cob_tip, false)).unwrap();

    let fork = Repo::create(dir.path().join("fork.git")).unwrap();
    ingest_pack(
        &fork.objects_dir(),
        &common::unsideband(&served),
        &PackLimits::default(),
        fork.object_format().kind(),
    )
    .unwrap();
    assert!(fork.contains(cob_tip), "pack contains the COB tip");
    assert!(fork.contains(tip), "pack contains the COB tip's mama");

    assert!(
        refused(knot_pack::upload_pack(
            &repo,
            &v2_fetch_body(checkpoint, false)
        )),
        "checkpoint want"
    );
}

#[test]
fn upload_pack_v0_serves_a_known_cob_tip() {
    let (dir, layout, did, tip) = seed(ObjectFormat::SHA1);
    let writer = layout.open(&did).unwrap();
    let cob_tip = commit_blob(&writer, "cob.txt", b"grumble\n", vec![tip]);
    create_ref(
        &writer,
        "refs/cobs/org.tangled.graph.collaborator/x",
        cob_tip,
    );
    let repo = layout.open(&did).unwrap();

    let mut body = pkt(format!("want {cob_tip} side-band-64k\n").as_bytes());
    body.extend(pkt(b"done\n"));
    body.extend_from_slice(b"0000");
    let served = knot_pack::upload_pack(&repo, &body).unwrap();

    let fork = Repo::create(dir.path().join("fork.git")).unwrap();
    ingest_pack(
        &fork.objects_dir(),
        &common::unsideband(&served),
        &PackLimits::default(),
        fork.object_format().kind(),
    )
    .unwrap();
    assert!(fork.contains(cob_tip), "v0 pack contains the COB tip");
}

#[test]
fn upload_pack_serves_a_tngl_keep_tip() {
    let (dir, layout, did, tip) = seed(ObjectFormat::SHA1);
    let writer = layout.open(&did).unwrap();
    let kept = commit_blob(&writer, "kept.txt", b"kept\n", vec![tip]);
    create_ref(
        &writer,
        "refs/tngl/keep/did%3aplc%3asquid/org.tangled.review.patch/x/y",
        kept,
    );
    let repo = layout.open(&did).unwrap();
    let served = knot_pack::upload_pack(&repo, &v2_fetch_body(kept, false)).unwrap();

    let fork = Repo::create(dir.path().join("fork.git")).unwrap();
    ingest_pack(
        &fork.objects_dir(),
        &common::unsideband(&served),
        &PackLimits::default(),
        fork.object_format().kind(),
    )
    .unwrap();
    assert!(fork.contains(kept), "pack contains the refs/tngl tip");
}

#[test]
fn cloning_to_index_with_multiple_packs_does_get_objs_included_in_both_packs() {
    let (_dir, layout, did, first) = seed(ObjectFormat::SHA1);
    let writer = layout.open(&did).unwrap();
    let bare = layout.repo_path(&did).unwrap();
    let kind = writer.object_format().kind();
    let commits = [&b"anemone\n"[..], &b"urchin\n"[..]]
        .into_iter()
        .scan(first, |parent, contents| {
            *parent = commit_blob(&writer, "reef.txt", contents, vec![*parent]);
            Some(*parent)
        })
        .collect::<Vec<_>>();
    let tip = commits[1];
    create_ref(&writer, "refs/heads/reef", tip);
    common::must(&bare, &["-c", "pack.writeBitmaps=false", "repack", "-adq"]);

    let head = commit_blob(&writer, "kelp.txt", b"kelp\n", vec![tip]);
    create_ref(&writer, "refs/heads/kelp", head);
    let shared = [first, commits[0]]
        .into_iter()
        .chain(
            std::iter::once(first)
                .chain(commits)
                .map(|commit| tree_and_blob(&writer, commit).0),
        )
        .collect::<Vec<_>>();
    let mut oids = writer
        .select_pack_objects_filtered(
            knot_git::Wants::new(&[head]),
            knot_git::Haves::new(&[tip]),
            knot_git::Filter::None,
            knot_git::PackBudget::unbounded(),
        )
        .unwrap()
        .send;
    oids.extend_from_slice(&shared);
    let mut pack = Vec::new();
    knot_pack::write_pack(&writer.objects_dir(), oids, None, &mut pack, kind).unwrap();
    ingest_pack(&writer.objects_dir(), &pack, &PackLimits::default(), kind).unwrap();
    let pack_dir = writer.objects_dir().join("pack");
    let indices = std::fs::read_dir(&pack_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "idx"))
        .collect::<Vec<_>>();
    let file = std::fs::File::create(pack_dir.join("multi-pack-index")).unwrap();
    let mut index = std::io::BufWriter::new(file);
    gix_pack::multi_index::write_from_index_paths(
        indices,
        &mut index,
        &mut gix::progress::Discard,
        &std::sync::atomic::AtomicBool::new(false),
        gix_pack::multi_index::write::Options { object_hash: kind },
    )
    .unwrap();
    std::io::Write::flush(&mut index).unwrap();

    let repo = layout.open(&did).unwrap();
    let served = knot_pack::upload_pack(&repo, &v2_fetch_body(head, false)).unwrap();
    assert!(
        common::index_into_bare(&[], &common::unsideband(&served)),
        "git index-pack should accept this clone"
    );
}

#[tokio::test]
async fn the_pack_cache_replays_then_invalidates_when_a_ref_is_hidden() {
    let (dir, layout, did, tip) = seed(ObjectFormat::SHA1);
    let writer = layout.open(&did).unwrap();
    let secret = commit_blob(&writer, "secret.txt", b"hidden\n", vec![tip]);
    create_ref(&writer, "refs/heads/secret", secret);

    let router = knot_pack::router(
        knot_acl::Repos::new(layout),
        serve_dids(),
        std::sync::Arc::new(knot_runtime::SystemClock),
    );

    let body = v2_fetch_body(tip, false);
    let first = post_upload(&router, did.as_str(), body.clone()).await;
    let second = post_upload(&router, did.as_str(), body).await;
    assert_eq!(
        first, second,
        "a cache hit replays the leader's bytes exactly"
    );
    let fork = Repo::create(dir.path().join("fork.git")).unwrap();
    ingest_pack(
        &fork.objects_dir(),
        &common::unsideband(&first),
        &PackLimits::default(),
        fork.object_format().kind(),
    )
    .unwrap();
    assert!(
        fork.contains(tip),
        "the cached pack contains the wanted tip"
    );

    let secret_body = v2_fetch_body(secret, false);
    let warm = post_upload(&router, did.as_str(), secret_body.clone()).await;
    assert!(
        !common::unsideband(&warm).is_empty(),
        "the visible secret want is served and cached"
    );

    hide_secret_ref(&writer);
    let after = post(&router, did.as_str(), secret_body).await.status();
    assert_eq!(
        after,
        StatusCode::BAD_REQUEST,
        "once hidden the cached pack isn't replayed"
    );
}

fn maint_opts() -> knot_maintenance::Options {
    knot_maintenance::Options {
        repack_max_objects: ObjectCount::new(1_000_000),
        geometric_factor: knot_maintenance::GeometricFactor::full_repack(),
        loose_threshold: ObjectCount::new(0),
        prune_grace: knot_maintenance::PruneGrace::from_secs(0),
        full_repack_interval: knot_maintenance::FullRepackInterval::from_secs(432_000),
        reflog_floor: knot_maintenance::ReflogRetention::from_secs(i64::MAX as u64 / 4),
        commit_graph: false,
        multi_pack_index: false,
        bitmap: true,
    }
}

fn pack_object_count(pack: &[u8]) -> u32 {
    assert_eq!(
        &pack[..4],
        b"PACK",
        "a served body begins with the pack signature"
    );
    u32::from_be_bytes([pack[8], pack[9], pack[10], pack[11]])
}

#[test]
fn the_bitmap_fast_path_serves_the_same_pack_as_the_object_walk() {
    [ObjectFormat::SHA1, ObjectFormat::SHA256]
        .into_iter()
        .for_each(|format| {
            let (dir, layout, did, tip) = seed(format);
            let repo = layout.open(&did).unwrap();
            let body = v2_fetch_body(tip, false);
            let walk = common::unsideband(&knot_pack::upload_pack(&repo, &body).unwrap());

            let now = UnixSeconds::new(1_700_000_500);
            assert!(
                knot_maintenance::run_repo(&repo, now, &maint_opts())
                    .unwrap()
                    .bitmap,
                "{format:?} seed packs a bitmap"
            );

            let fast = common::unsideband(&knot_pack::upload_pack(&repo, &body).unwrap());
            assert_eq!(
                pack_object_count(&fast),
                pack_object_count(&walk),
                "{format:?} reuse vs walk count"
            );

            let did = RepoDid::new("did:plc:clam").unwrap();
            let fork = Layout::new(dir.path().join("fork"))
                .with_object_format(format)
                .create(&did)
                .unwrap();
            ingest_pack(
                &fork.objects_dir(),
                &fast,
                &PackLimits::default(),
                fork.object_format().kind(),
            )
            .unwrap();
            let closure: std::collections::HashSet<Oid> = fork
                .select_pack_objects(knot_git::Wants::new(&[tip]), knot_git::Haves::new(&[]))
                .unwrap()
                .into_iter()
                .collect();
            assert!(
                fork.contains(tip) && closure.len() as u32 == pack_object_count(&fast),
                "{format:?} fast-path ingests as tip closure"
            );
        });
}

fn tree_and_blob(repo: &Repo, commit: Oid) -> (Oid, Oid) {
    let tree = repo
        .git()
        .find_commit(commit.object_id())
        .unwrap()
        .tree()
        .unwrap();
    let blob = tree.iter().next().unwrap().unwrap().object_id();
    (Oid::from(tree.id), Oid::from(blob))
}

#[test]
fn bitmapped_tree_and_blob_wants_keep_the_walks_visibility() {
    [ObjectFormat::SHA1, ObjectFormat::SHA256]
        .into_iter()
        .for_each(|format| {
            let (_dir, layout, did, tip) = seed(format);
            let writer = layout.open(&did).unwrap();
            let secret = commit_blob(&writer, "secret.txt", b"hidden\n", vec![tip]);
            create_ref(&writer, "refs/heads/secret", secret);
            hide_secret_ref(&writer);
            let cob = commit_blob(&writer, "cob.txt", b"grumble\n", vec![tip]);
            create_ref(&writer, "refs/cobs/org.tangled.graph.collaborator/x", cob);

            let repo = layout.open(&did).unwrap();
            let now = UnixSeconds::new(1_700_000_500);
            assert!(
                knot_maintenance::run_repo(&repo, now, &maint_opts())
                    .unwrap()
                    .bitmap,
                "{format:?} seed packs a bitmap"
            );
            // landed after the repack, so only the walk past the bitmap sees it
            let late = commit_blob(&writer, "late.txt", b"late\n", vec![tip]);
            create_ref(&writer, "refs/heads/late", late);
            // after the repack too, which prunes it otherwise
            let dangling = commit_blob(&writer, "dangle.txt", b"dangling\n", Vec::new());

            let repo = layout.open(&did).unwrap();
            assert!(
                knot_git::unreachable_via_bitmap(&repo, &[tip], &[])
                    .unwrap()
                    .is_some(),
                "{format:?} wants are checked against the bitmap"
            );
            [
                (tip, true),
                (cob, true),
                (late, true),
                (secret, false),
                (dangling, false),
            ]
            .into_iter()
            .for_each(|(commit, served)| {
                let (tree, blob) = tree_and_blob(&repo, commit);
                [("tree", tree), ("blob", blob)]
                    .into_iter()
                    .for_each(|(kind, want)| {
                        let refusal =
                            refused(knot_pack::upload_pack(&repo, &v2_fetch_body(want, false)));
                        assert_eq!(
                            !refusal, served,
                            "{format:?} {kind} of {commit} served={served}"
                        );
                    });
            });
        });
}
