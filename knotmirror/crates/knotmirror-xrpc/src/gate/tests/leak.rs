use std::path::Path;
use std::sync::Arc;

use leak_testkit::{Caller, Lexicons, Pool, Request, Service};

use super::*;
use crate::routes::proxy::READS;

/// the same length as `PRIVATE`, otherwise content-length differs between the two answers
const TWIN: &str = "did:plc:twins";
/// a language only the private repo's index holds
const INDEXED: &str = "Damsonscript";

#[derive(Clone)]
struct Key {
    did: String,
    seed: u8,
}

impl Key {
    fn of(actor: &Actor) -> Self {
        Self {
            did: actor.did.clone(),
            seed: actor.seed,
        }
    }

    fn claims(&self, audience: &str, lxm: &str, repo: &str) -> Value {
        json!({
            "iss": self.did,
            "aud": audience,
            "lxm": lxm,
            "iat": now(),
            "exp": now() + 60,
            "jti": format!("{:x}", rand_id()),
            "repos": [repo],
        })
    }

    fn sign(&self, claims: &Value) -> String {
        sign_with(self.seed, claims)
    }
}

struct Keys {
    mirror: Key,
    bobbin: Key,
    stranger: Key,
    knot: Key,
    other_knot: Key,
    removed: Key,
    /// the owner's. every write carries it, which leaves the gate as the only thing refusing
    push: String,
    collaborator_push: String,
    removed_push: String,
}

impl Keys {
    fn bobbin(&self, nsid: &str, repo: &str, edit: impl FnOnce(&mut Value)) -> String {
        let mut claims = self.bobbin.claims(&self.mirror.did, nsid, repo);
        edit(&mut claims);
        self.bobbin.sign(&claims)
    }

    fn from(&self, key: &Key, nsid: &str, repo: &str) -> String {
        key.sign(&key.claims(&self.mirror.did, nsid, repo))
    }

    /// a write carries the user's push token and bobbin's in the url, everything else
    /// carries the service's in the header
    fn carry(&self, request: &mut Request, token: Option<String>) {
        self.carry_pushing(request, &self.push, token);
    }

    fn carry_pushing(&self, request: &mut Request, push: &str, token: Option<String>) {
        if READS.contains(&request.nsid.as_str()) {
            request.header("atproto-proxy", &format!("{}#tangled_knot", self.knot.did));
        }
        if WRITES.contains(&request.nsid.as_str()) {
            request.bearer(push);
            if let Some(token) = token {
                request.query(names::LINK_PARAM, &token);
            }
        } else if let Some(token) = token {
            request.bearer(&token);
        }
    }
}

fn notice(nsid: &str) -> bool {
    nsid.starts_with("org.tangled.space.notify") || nsid.starts_with("org.tangled.knot.notify")
}

type Mint = fn(&Keys, &str, &str) -> Option<String>;

fn callers(keys: &Arc<Keys>) -> Vec<Caller> {
    let minted: [(&str, Mint); 16] = [
        ("nobody", |_, _, _| None),
        ("a stranger", |k, nsid, repo| {
            Some(k.from(&k.stranger, nsid, repo))
        }),
        ("the mirror itself", |k, nsid, repo| {
            Some(k.from(&k.mirror, nsid, repo))
        }),
        ("the knot of another repo", |k, nsid, _| {
            Some(k.from(&k.other_knot, nsid, OTHER_PRIVATE))
        }),
        ("bobbin for another private repo", |k, nsid, _| {
            Some(k.bobbin(nsid, OTHER_PRIVATE, |_| {}))
        }),
        ("bobbin for a public repo", |k, nsid, _| {
            Some(k.bobbin(nsid, PUBLIC, |_| {}))
        }),
        ("bobbin for another method", |k, nsid, repo| {
            let other = match nsid {
                "org.tangled.temp.git.listBranches" => "org.tangled.temp.git.getTree",
                _ => "org.tangled.temp.git.listBranches",
            };
            Some(k.bobbin(other, repo, |_| {}))
        }),
        ("bobbin for another audience", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| c["aud"] = json!(k.stranger.did)))
        }),
        ("bobbin, expired", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| c["exp"] = json!(now() - 10)))
        }),
        ("bobbin with no method", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| {
                c.as_object_mut().unwrap().remove("lxm");
            }))
        }),
        (
            "bobbin's claims under someone else's key",
            |k, nsid, repo| Some(sign_with(9, &k.bobbin.claims(&k.mirror.did, nsid, repo))),
        ),
        ("bobbin with no repos", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| {
                c.as_object_mut().unwrap().remove("repos");
            }))
        }),
        ("bobbin with only the old repo string", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| {
                c.as_object_mut().unwrap().remove("repos");
                c["repo"] = json!(repo);
            }))
        }),
        ("bobbin with repos that isn't a list", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| c["repos"] = json!(repo)))
        }),
        ("bobbin with an empty list", |k, nsid, repo| {
            Some(k.bobbin(nsid, repo, |c| c["repos"] = json!([])))
        }),
        ("garbage", |_, _, _| Some("a.b.c".to_owned())),
    ];
    let mut callers: Vec<Caller> = minted
        .into_iter()
        .map(|(name, mint)| {
            let keys = keys.clone();
            Caller::new(name, move |request, for_| {
                keys.carry(request, mint(&keys, for_.nsid, for_.repo));
            })
        })
        .collect();
    let removed = keys.clone();
    callers.push(Caller::new(
        "a removed collaborator",
        move |request, for_| {
            let token = removed.from(&removed.removed, for_.nsid, for_.repo);
            removed.carry_pushing(request, &removed.removed_push, Some(token));
        },
    ));
    let keys = keys.clone();
    callers.push(Caller::new(
        "bobbin's token in the other place",
        move |request, for_| {
            let token = keys.bobbin(for_.nsid, for_.repo, |_| {});
            match WRITES.contains(&for_.nsid) {
                true => request.bearer(&token),
                false => request.query(names::LINK_PARAM, &token),
            }
        },
    ));
    callers
}

fn member(keys: &Arc<Keys>, name: &str, push: fn(&Keys) -> &str) -> Caller {
    let keys = keys.clone();
    Caller::new(name, move |request, for_| {
        let token = match notice(for_.nsid) {
            true => keys.from(&keys.knot, for_.nsid, for_.repo),
            false => keys.bobbin(for_.nsid, for_.repo, |_| {}),
        };
        keys.carry_pushing(request, push(&keys), Some(token));
    })
}

/// a minimal lexicon for the com.atproto reads, which have no lexicon file in this repo
fn atproto(id: &str, repo: &str) -> Value {
    json!({
        "lexicon": 1,
        "id": id,
        "defs": { "main": {
            "type": "query",
            "parameters": {
                "type": "params",
                "required": [repo],
                "properties": { repo: { "type": "string", "format": "did" } },
            },
        } },
    })
}

/// held from a knot no test serves, so only the language index sees the row
async fn index_privately(db: &knotmirror_db::Db, head: &str) {
    let did = Did::new_owned(PRIVATE).unwrap();
    db.upsert_private_repo(&did, "https://knot.invalid/", None)
        .await
        .unwrap();
    let row = db
        .pending_private_repos(i64::MAX, 1)
        .await
        .unwrap()
        .remove(0);
    db.mark_private_synced(&row, "main", Some(head))
        .await
        .unwrap();
    db.set_private_languages(&did, Some(head), &[(INDEXED.to_owned(), 7)])
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_repo_answers_like_a_missing_one_on_every_route() {
    let listed: Vec<&str> = GATED.iter().chain(READS).copied().collect();
    let Some(db) = knotmirror_db::test_support::test_db().await else {
        return;
    };
    let w = world_listing_with_db(true, &listed, db.clone()).await;
    index_privately(&db, &w.head).await;
    let quince = w.branch("quince", &w.head, "quince.txt", "medlar jelly\n");
    let (fake_knot, audience) = w.knot().await;
    let (knot, other_knot) = (Actor::new("knot", 7), Actor::new("otherknot", 8));
    let (collaborator, removed) = (Actor::new("collaborator", 10), Actor::new("removed", 11));
    {
        let mut docs = w.docs.lock().unwrap();
        let knot_url = docs[PRIVATE]["service"][0]["serviceEndpoint"].clone();
        let elsewhere = json!("http://127.0.0.1:9");
        let hosting = |mut document: Value, url: &Value| {
            document["service"] = json!([{
                "id": "#tangled_knot",
                "type": "TangledKnot",
                "serviceEndpoint": url,
            }]);
            document
        };
        let cellar = json!({ "@context": ["https://www.w3.org/ns/did/v1"], "id": OTHER_PRIVATE });
        docs.insert(
            knot.did.clone(),
            hosting(knot.signer.did_document(), &knot_url),
        );
        docs.insert(
            other_knot.did.clone(),
            hosting(other_knot.signer.did_document(), &elsewhere),
        );
        docs.insert(OTHER_PRIVATE.to_owned(), hosting(cellar, &elsewhere));
        for actor in [&collaborator, &removed] {
            docs.insert(actor.did.clone(), actor.signer.did_document());
        }
    }
    let keys = Arc::new(Keys {
        mirror: Key::of(&w.mirror),
        bobbin: Key::of(&w.bobbin),
        stranger: Key::of(&w.stranger),
        knot: Key::of(&knot),
        other_knot: Key::of(&other_knot),
        removed: Key::of(&removed),
        push: w.owner.sign(&w.owner.claims(&audience, PUSH)),
        collaborator_push: collaborator.sign(&collaborator.claims(&audience, PUSH)),
        removed_push: removed.sign(&removed.claims(&audience, PUSH)),
    });

    let lexicons = Lexicons::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../lexicons"));
    let pool = Pool {
        private: PRIVATE.to_owned(),
        own: Some(OTHER_PRIVATE.to_owned()),
        public: PUBLIC.to_owned(),
        made_up: MISSING.to_owned(),
        twin: TWIN.to_owned(),
        user: Some(w.owner.did.clone()),
    };
    let served = crate::xrpc_routes()
        .into_iter()
        .map(|(nsid, _)| nsid)
        .chain(crate::routes::proxy::nsids());
    let social = knot_cobs::social_collections()[0].as_str().to_owned();
    let passed_on = "the mirror passes it to the knot the atproto-proxy header names without \
                     reading the repo, what comes back is the knot's to decide";
    let owner = member(&keys, "the owner", |k| &k.push);
    let mut service = Service::new(&w.url, lexicons, pool, owner, served);
    let plc_lookups = w.plc_lookups.clone();
    service = service
        .member(member(&keys, "a collaborator", |k| &k.collaborator_push))
        .footprint(move || {
            let plc_lookups = plc_lookups.clone();
            async move {
                [("plc".to_owned(), plc_lookups.load(Ordering::SeqCst))]
                    .into_iter()
                    .collect()
            }
        });
    for caller in callers(&keys) {
        service = service.caller(caller);
    }
    for (id, repo) in [
        ("com.atproto.repo.describeRepo", "repo"),
        ("com.atproto.repo.getRecord", "repo"),
        ("com.atproto.repo.listRecords", "repo"),
        ("com.atproto.sync.getBlocks", "did"),
        ("com.atproto.sync.getLatestCommit", "did"),
        ("com.atproto.sync.getRecord", "did"),
        ("com.atproto.sync.getRepo", "did"),
    ] {
        service = service
            .lexicon(atproto(id, repo))
            .nothing_private(id, passed_on);
    }
    let nonce = json!("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    let report = service
        .nothing_private("org.tangled.space.listRepoOps", passed_on)
        .skip(
            "org.tangled.space.listSpaces",
            "names no repo, and is passed on like the reads",
        )
        .skip(
            "org.tangled.temp.repo.listPrivateRepos",
            "names no repo, the proxy tests check only a listed service may list",
        )
        .user("sh.tangled.git.temp2.getCommitStats#actor")
        .owner_refused(
            "sh.tangled.repo.listCobVersions",
            "the repo holds no cob, so the owner's read opens it and finds no record, the cob \
             tests read real ones",
        )
        .nothing_private(
            "org.tangled.temp.git.syncFork",
            "a private repo can't be forked",
        )
        .value("org.tangled.space.registerNotify#endpoint", json!(w.url))
        .value("org.tangled.space.registerNotify#token", nonce.clone())
        .value("org.tangled.space.confirmNotify#token", nonce.clone())
        .value("org.tangled.space.confirmNotify#challenge", nonce)
        .canary("quince")
        .canary("medlar jelly")
        .canary(INDEXED)
        .list("repos", 2)
        .list("spaces", 1)
        .slot("uri", &format!("at://{{repo}}/{social}/abc"))
        .value("ref", json!(w.head))
        .value("org.tangled.temp.git.getRef#ref", json!("refs/heads/main"))
        .value("org.tangled.temp.git.getBlob#ref", json!(quince))
        .value("org.tangled.temp.git.getBlob#path", json!("quince.txt"))
        .value("org.tangled.temp.git.getEntry#path", json!("file.txt"))
        .value("sh.tangled.git.temp2.getBlame#path", json!("file.txt"))
        .value("prefix", json!("src"))
        .value("base", json!(w.base))
        .value("head", json!(w.head))
        .value("from", json!(w.base))
        .value("to", json!(w.head))
        .value("baseCommit", json!(w.base))
        .value("headCommit", json!(w.head))
        .value("baseCommit1", json!(w.base))
        .value("baseCommit2", json!(w.head))
        .value("headCommit1", json!(w.base))
        .value("headCommit2", json!(w.head))
        .value("targetCommit", json!(w.base))
        .value("sourceCommit", json!(w.head))
        .value("target.commit", json!(w.head))
        .value("source.commit", json!(quince))
        .value("branch", json!("main"))
        .value("org.tangled.temp.git.deleteBranch#branch", json!("quince"))
        .value("style", json!("merge"))
        .value("collection", json!(social))
        .value("rev", json!("3jzfcijpj2z2a"))
        .value("ops", json!([]))
        .value("blocks", json!({ "$bytes": "" }))
        .check()
        .await;
    report.assert_clean();

    let read = fake_knot.read.lock().unwrap().clone();
    for method in READS
        .iter()
        .filter(|method| !method.ends_with("listSpaces"))
    {
        assert!(
            read.contains(&format!("/xrpc/{method}")),
            "no read of {method} reached the knot: {read:?}"
        );
        let answer = reqwest::Client::new()
            .get(format!("{}/xrpc/{method}?repo={PRIVATE}", w.url))
            .bearer_auth(keys.bobbin(method, PRIVATE, |_| {}))
            .header("atproto-proxy", format!("{}#tangled_knot", knot.did))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), StatusCode::OK, "{method}");
        assert_eq!(answer.headers()["cache-control"], "no-store", "{method}");
    }
}
