mod common;

use http::StatusCode;
use knot_index::{LeaseRecord, Resolved};
use knot_types::{AccountDid, Did, Indexers, RepoDid, RepoName, RepoRkey, ServiceDid, Visibility};
use serde_json::json;

use common::{
    Answer, NO_DATE_OR_LENGTH, World, asked_as_missing, bearer_headers, bobbin, declared,
    get_answer, knot_service_did, nsid, owner, post_authed, stranger,
};

const OPS: &str = "org.tangled.space.listRepoOps";
const REFRESH: &str = "org.tangled.space.refreshLease";

enum Load {
    Registry,
    IndexerList,
}

async fn ops(world: &World, repo: &RepoDid, caller: &AccountDid) -> Answer {
    let headers = bearer_headers(&nsid(OPS), caller, &knot_service_did());
    let path = format!("/xrpc/{OPS}?space={repo}");
    get_answer(world, &path, headers, repo, NO_DATE_OR_LENGTH).await
}

async fn check_answers(world: &World, repo: &RepoDid, registry: bool, lists: bool) {
    let index = &world.state.index;
    assert_eq!(
        index.visibility_of(repo),
        if registry {
            Resolved::Ready(Some(Visibility::Private))
        } else {
            Resolved::Warming
        }
    );
    assert_eq!(index.indexer_entries(repo).is_warming(), !lists);

    let denied = if registry {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    for (caller, owns, renewed) in [
        (owner(), true, false),
        (stranger(), false, false),
        (bobbin(), false, true),
    ] {
        if registry && (owns || renewed && lists) {
            let (status, _, body) = ops(world, repo, &caller).await;
            assert_eq!(status, StatusCode::OK, "{caller}: {body}");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&body).unwrap(),
                json!({"ops": []})
            );
        } else {
            let (status, _, body) = asked_as_missing(
                repo,
                async |target| ops(world, target, &caller).await,
                &format!("{caller}, registry={registry}, lists={lists}"),
            )
            .await;
            assert_eq!(status, denied, "{caller}: {body}");
        }
    }

    if !registry || !lists {
        let (status, body) =
            post_authed(world, &nsid(REFRESH), &owner(), json!({"repo": repo})).await;
        let absent = if registry { "indexer list" } else { "registry" };
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "ProjectionWarming");
        assert_eq!(
            body["message"],
            format!("{absent} projection is still warming, please retry shortly")
        );
    }

    let (status, _) = asked_as_missing(
        repo,
        async |target| {
            post_authed(world, &nsid(REFRESH), &stranger(), json!({"repo": target})).await
        },
        "stranger refreshing leases",
    )
    .await;
    assert_eq!(
        status,
        if registry {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        }
    );
    assert_eq!(index.visibility_of(repo).is_warming(), !registry);
    assert_eq!(index.indexer_entries(repo).is_warming(), !lists);
    assert!(index.effective_collaborators(repo).is_warming());
}

#[tokio::test]
async fn registry_and_indexer_list_can_load_in_either_order() {
    for first in [Load::Registry, Load::IndexerList] {
        let world = World::warming_unmetered();
        let index = &world.state.index;
        let repo = RepoDid::new("did:plc:bootfixture").unwrap();
        world.layout.create(&repo).unwrap();
        world.write_registration(
            &repo,
            &RepoName::new("boot").unwrap(),
            &RepoRkey::new("boot").unwrap(),
            Visibility::Private,
        );
        world.publish_service(
            &Did::new_owned(bobbin().as_str()).unwrap(),
            "#tangled_indexer",
            "https://bobbin.example",
        );
        let entry = declared(bobbin().as_str(), &[OPS]);
        world.write_indexer_lists_as(&repo, &Indexers::new(vec![entry]).unwrap(), &owner(), &[]);

        let now = world.state.now();
        index.load_leases(
            vec![LeaseRecord {
                repo: repo.clone(),
                indexer: ServiceDid::from(bobbin()),
                renewed_at: now,
            }],
            now,
        );

        check_answers(&world, &repo, false, false).await;
        match first {
            Load::Registry => {
                index.refresh_registry().unwrap();
                check_answers(&world, &repo, true, false).await;
                index.refresh_indexers(&repo).unwrap();
            }
            Load::IndexerList => {
                index.refresh_indexers(&repo).unwrap();
                check_answers(&world, &repo, false, true).await;
                index.refresh_registry().unwrap();
            }
        }
        check_answers(&world, &repo, true, true).await;
    }
}
