use std::cell::Cell;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use bobbin_languages::LanguageIndex;
use bobbin_query::{Term, Text};
use bobbin_runtime::SystemClock;
use bobbin_search::{
    DEFAULT_WRITER_HEAP_BYTES, Facet, FacetKind, SearchCursor, SearchFilters, SearchIndex,
    SearchRequest, Sort, TextTerm, TicketKind, TicketState,
};
use bobbin_testkit::{at, did, rkey};
use bobbin_types::ids::nsid_static;
use bobbin_types::search::{RepoText, SearchDoc, SearchSink, TicketFacets, ticket_facet_kind};
use divan::counter::ItemsCount;
use divan::{Bencher, black_box};
use gix_hash::ObjectId;
use jacquard_common::DefaultStr;
use jacquard_common::types::string::Did;
use tokio::runtime::Runtime;
use tokio::task::JoinSet;

const REPO: &str = "org.tangled.repo.manifest";
const TICKET: &str = "org.tangled.track.ticket";
const COMMENT: &str = "org.tangled.feed.comment";
const PROFILE: &str = "org.tangled.actor.profile";
const STRING: &str = "org.tangled.snippet.string";
const LABEL: &str = "org.tangled.label.definition";

/// repos per primary language in prod
const TOP_LANGUAGES: &[(&str, usize)] = &[
    ("TypeScript", 2_788),
    ("Rust", 2_050),
    ("JavaScript", 1_297),
    ("Go", 1_181),
    ("Python", 1_161),
    ("HTML", 745),
    ("Nix", 727),
    ("OCaml", 554),
    ("Shell", 482),
    ("Zig", 422),
    ("C", 337),
    ("Gleam", 291),
    ("Lua", 263),
    ("Swift", 237),
    ("Java", 169),
    ("C++", 162),
    ("Kotlin", 127),
    ("Ruby", 115),
    ("Elixir", 88),
    ("Haskell", 48),
];

/// words the synthetic text is made of
static STEMS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    "rust python golang gopher javascript typescript ruby swift ocaml haskell clang cmake \
    cache client server parser router socket stream search index query token record handle \
    avatar mirror spindle bobbin knot tangled atproto lexicon hydrant pocket jetstream kelp \
    barnacle urchin anemone squid reef tide ocean harbor vessel anchor beacon signal metric \
    trace worker queue buffer column segment posting phrase prefix filter cursor offset \
    window commit branch merge rebase patch diff blame tree blob object pack bundle deploy \
    config secret policy guard limit budget memory"
        .split_whitespace()
        .collect()
});

const BOTNET_LANGUAGES: &[&str] = &[
    "OCaml",
    "Python",
    "Go",
    "Ruby",
    "Haskell",
    "Rust",
    "JavaScript",
    "TypeScript",
    "Swift",
    "C++",
    "C",
];

/// two workers and two blocking threads, like a 2 vcpu instance
static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .expect("runtime")
});

fn main() {
    divan::Divan::default()
        .max_time(Duration::from_secs(3))
        .config_with_args()
        .main();
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) as usize) % bound
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }

    /// `count` words drawn from `variants` spellings of each stem
    fn words(&mut self, count: usize, variants: usize) -> String {
        (0..count)
            .map(|_| {
                let stem = self.pick(&STEMS);
                match self.below(variants) {
                    v if v < 8 => (*stem).to_owned(),
                    v => format!("{stem}{v:03x}"),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn repo_did(i: usize) -> Did<DefaultStr> {
    did(&format!("did:plc:repo{i:016x}"))
}

fn user_did(i: usize) -> Did<DefaultStr> {
    did(&format!("did:plc:user{i:016x}"))
}

fn doc(
    owner: &Did<DefaultStr>,
    nsid: &'static str,
    rkey: &str,
    title: String,
    body: String,
) -> SearchDoc {
    SearchDoc {
        uri: at(&format!("at://{owner}/{nsid}/{rkey}")),
        nsid: nsid_static(nsid),
        title,
        body,
        author: Some(owner.clone()),
        created_at: None,
        repo: None,
        ticket: None,
        repo_text: None,
    }
}

struct Corpus {
    search: SearchIndex,
    languages: LanguageIndex,
    sample_repo: Did<DefaultStr>,
}

/// a prod-shaped index, `scale` times the size of prod's
fn corpus(scale: f64) -> &'static Corpus {
    static BUILT: Mutex<Vec<(f64, &'static Corpus)>> = Mutex::new(Vec::new());
    let mut built = BUILT.lock().expect("corpus lock");
    if let Some((_, corpus)) = built.iter().find(|(s, _)| *s == scale) {
        return corpus;
    }
    let corpus = Box::leak(Box::new(RUNTIME.block_on(Corpus::build(scale))));
    built.push((scale, corpus));
    corpus
}

impl Corpus {
    async fn build(scale: f64) -> Self {
        let scaled = |n: usize| ((n as f64) * scale).round() as usize;
        let repos = scaled(20_774);
        let profiles = scaled(16_690);
        let mut rng = Rng(0x5eed_c0de_2026_1112);
        let languages = LanguageIndex::new();
        let mut docs = Vec::new();

        let mut primaries: Vec<Option<&str>> = TOP_LANGUAGES
            .iter()
            .flat_map(|&(name, n)| std::iter::repeat_n(Some(name), scaled(n)))
            .collect();
        let long_tail: Vec<String> = (0..60).map(|i| format!("Tail{i}")).collect();
        let typed = repos.saturating_sub(primaries.len()) * 7 / 10;
        primaries.extend(
            long_tail
                .iter()
                .cycle()
                .take(typed)
                .map(|l| Some(l.as_str())),
        );
        primaries.resize(repos, None);
        rng.shuffle(&mut primaries);

        // "lang" and "rust" appear in as many docs as they do in prod
        let lang_repos = scaled(28).max(1);
        let lang_tickets = scaled(73).max(1);
        let rust_repos = scaled(520).max(4);
        for (i, primary) in primaries.into_iter().enumerate() {
            let repo = repo_did(i);
            if let Some(primary) = primary {
                languages.apply(
                    &repo,
                    ObjectId::null(gix_hash::Kind::Sha1),
                    [(primary, 10_000)],
                );
            }
            let mut title = format!("{}-{}", rng.pick(&STEMS), i % 997);
            if i % 400 == 0 {
                title.push_str("-kelp");
            }
            let mut body = rng.words(18, 512);
            if i < lang_repos {
                body.push_str(" zig-lang nix-lang");
            }
            if i < rust_repos {
                body.push_str(" rust");
            }
            docs.push(SearchDoc {
                author: Some(user_did(i % profiles)),
                created_at: Some(1_760_000_000 + i as i64),
                repo: Some(repo.clone()),
                repo_text: Some(RepoText {
                    topics: vec![
                        (*rng.pick(&STEMS)).to_owned(),
                        (*rng.pick(&STEMS)).to_owned(),
                    ],
                    website: Some(format!("https://{}.example.org", STEMS[i % STEMS.len()])),
                    is_fork: false,
                }),
                ..doc(&repo, REPO, "self", title, body)
            });
        }

        let sample_repo = repo_did(0);
        for i in 0..scaled(26_553) {
            let repo = if i < 60 {
                sample_repo.clone()
            } else {
                repo_did(rng.below(repos))
            };
            let author = user_did(rng.below(profiles));
            let mut title = rng.words(6, 256);
            if i < 25 {
                title.push_str(" kelp");
            }
            let mut body = rng.words(28, 512);
            if i < lang_tickets {
                body.push_str(" rust-lang");
            }
            docs.push(SearchDoc {
                author: Some(author.clone()),
                created_at: Some(1_761_000_000 + i as i64),
                repo: Some(repo.clone()),
                ticket: Some(TicketFacets {
                    kind: ticket_facet_kind(i % 100 < 35),
                    state: match i % 100 {
                        0..=26 => "open",
                        27..=56 => "closed",
                        _ => "completed",
                    }
                    .to_owned(),
                    labels: vec![rkey(&format!("lbl{}", i % 8))],
                    assignees: if i % 4 == 0 { vec![author] } else { Vec::new() },
                }),
                ..doc(&repo, TICKET, &format!("t{i}"), title, body)
            });
        }

        for i in 0..scaled(18_102) {
            let author = user_did(rng.below(profiles));
            let body = rng.words(22, 512);
            docs.push(SearchDoc {
                created_at: Some(1_762_000_000 + i as i64),
                ..doc(&author, COMMENT, &format!("c{i}"), String::new(), body)
            });
        }

        for i in 0..profiles {
            let body = rng.words(10, 256);
            docs.push(doc(
                &user_did(i),
                PROFILE,
                "self",
                format!("handle{i}.tngl.sh"),
                body,
            ));
        }

        for i in 0..scaled(1_566) {
            let author = user_did(rng.below(profiles));
            let body = rng.words(16, 512);
            docs.push(SearchDoc {
                created_at: Some(1_763_000_000 + i as i64),
                ..doc(
                    &author,
                    STRING,
                    &format!("s{i}"),
                    format!("snippet_{i}.rs"),
                    body,
                )
            });
        }

        for i in 0..scaled(48_093) {
            let repo = repo_did(i % repos);
            let name = format!("label{}", i % 8);
            docs.push(SearchDoc {
                created_at: Some(1_760_500_000 + i as i64),
                repo: Some(repo.clone()),
                ..doc(&repo, LABEL, &format!("lbl{}", i % 8), name, String::new())
            });
        }

        rng.shuffle(&mut docs);
        let search = SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new()))
            .expect("search index");
        // shrinking commits leave about as many segments as prod has
        let weights = [26, 22, 18, 12, 8, 5, 3, 2, 1, 1, 1, 1];
        let total = docs.len();
        let mut docs = docs.into_iter();
        for weight in weights {
            for doc in docs.by_ref().take(total * weight / 100) {
                search.upsert(doc).await;
            }
            search.flush().await;
        }
        for doc in docs {
            search.upsert(doc).await;
        }
        search.flush().await;

        Self {
            search,
            languages,
            sample_repo,
        }
    }

    async fn run(&self, request: SearchRequest) -> usize {
        self.search
            .search(request)
            .await
            .expect("search")
            .hits
            .len()
    }

    /// parses, builds and runs a query the way xrpc does for `type=repo`
    async fn query(&self, q: &str) -> usize {
        match repo_request(&self.languages, q) {
            Some(request) => self.run(request).await,
            None => 0,
        }
    }
}

fn page(text: Vec<TextTerm>, filters: SearchFilters) -> SearchRequest {
    let has_text = text.iter().any(|t| !t.negated && !t.text.trim().is_empty());
    SearchRequest {
        text,
        filters,
        sort: if has_text {
            Sort::Relevance
        } else {
            Sort::CreatedDesc
        },
        cursor: SearchCursor::Start,
        limit: 30,
        state_counts: false,
    }
}

fn repo_filters(facets: Vec<Facet>) -> SearchFilters {
    SearchFilters {
        nsid: Some(nsid_static(REPO)),
        facets,
        ..SearchFilters::default()
    }
}

/// xrpc's build_request for `type=repo`, or None where it rejects the query
fn repo_request(languages: &LanguageIndex, q: &str) -> Option<SearchRequest> {
    let mut text = Vec::new();
    let mut facets = Vec::new();
    for clause in bobbin_query::parse(q).ok()?.clauses {
        let negated = clause.negated;
        match clause.term {
            Term::Text(t) => {
                let prefix = matches!(t, Text::Word(_));
                let (Text::Word(t) | Text::Phrase(t)) = t;
                text.push(TextTerm {
                    text: t,
                    negated,
                    prefix,
                });
            }
            Term::Language(names) => facets.push(Facet {
                negated,
                kind: FacetKind::Repo(
                    languages.repos_with_primary(names.iter().map(String::as_str)),
                ),
            }),
            _ => unreachable!("bench queries only use text and language:"),
        }
    }
    Some(page(text, repo_filters(facets)))
}

fn botnet_query(rng: &mut Rng, langs: usize, languages: usize) -> String {
    std::iter::repeat_n("lang", langs)
        .chain(std::iter::repeat_n("language", languages))
        .map(|qualifier| format!("{qualifier}:{}", rng.pick(BOTNET_LANGUAGES)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// the median botnet query
static BOTNET_MEDIAN: LazyLock<String> = LazyLock::new(|| botnet_query(&mut Rng(1), 31, 16));

#[derive(Clone, Copy, Debug)]
enum Workload {
    /// shaped like the captured botnet traffic, 19 to 45 `lang:` and 5 to 17 `language:` clauses
    Botnet,
    BotnetTextOnly,
    Human(usize),
    PastedError,
    Distinct64,
}

const WORKLOADS: &[Workload] = &[
    Workload::Botnet,
    Workload::BotnetTextOnly,
    Workload::Human(1),
    Workload::Human(2),
    Workload::Human(3),
    Workload::Human(4),
    Workload::Human(6),
    Workload::PastedError,
    Workload::Distinct64,
];

impl Workload {
    fn queries(self) -> Vec<String> {
        match self {
            Self::Botnet => {
                let mut rng = Rng(0xb07);
                (0..200)
                    .map(|_| {
                        let langs = 19 + rng.below(27);
                        let languages = 5 + rng.below(13);
                        botnet_query(&mut rng, langs, languages)
                    })
                    .collect()
            }
            Self::BotnetTextOnly => Self::Botnet
                .queries()
                .iter()
                .map(|q| {
                    q.split(' ')
                        .filter(|w| !w.starts_with("language:"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect(),
            Self::Human(words) => (0..24).map(|i| human_query(i, words)).collect(),
            Self::PastedError => PASTED_ERRORS.iter().map(|&q| q.to_owned()).collect(),
            Self::Distinct64 => (0..4).map(|i| distinct_prefixes(64, i * 17)).collect(),
        }
    }
}

/// `words` stems, with some queries cutting every word short and some only the later ones
fn human_query(i: usize, words: usize) -> String {
    (0..words)
        .map(|pos| {
            let stem = STEMS[(i * 7 + pos * 13 + words * 3) % STEMS.len()];
            let cut = match i % 3 {
                0 => true,
                1 => pos * 2 >= words,
                _ => false,
            };
            if cut { &stem[..3 + pos % 2] } else { stem }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn distinct_prefixes(n: usize, offset: usize) -> String {
    let mut prefixes: Vec<&str> = Vec::new();
    for stem in STEMS.iter() {
        if !prefixes.contains(&&stem[..3]) {
            prefixes.push(&stem[..3]);
        }
    }
    (0..n)
        .map(|i| prefixes[(offset + i) % prefixes.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

const PASTED_ERRORS: &[&str] = &[
    "error router server stream handler failed at offset 4096 worker queue buffer limit policy guard rejected socket token while reading commit pack object from mirror index segment",
    "panic in bobbin search query parser at column 18 unexpected token cursor window limit exceeded while scanning segment posting phrase prefix filter for repo record",
    "knot mirror sync worker failed to rebase branch onto commit patch diff hunk rejected by policy guard while writing pack bundle blob tree object to storage",
    "spindle deploy worker memory budget limit reached in queue buffer trace metric signal reported stalled socket stream client handle on harbor vessel beacon",
    "atproto lexicon record validation failed for handle avatar mirror router rejected malformed token header in jetstream hydrant pocket event stream at cursor offset",
    "clang cmake build failed in target bundle config secret policy missing symbol cache parser router socket client server stream buffer column metric trace",
    "typescript javascript client router failed to fetch search index query page offset window limit exceeded while hydrating repo manifest ticket comment record",
    "rust python golang worker queue stalled on ocean tide reef harbor vessel anchor beacon signal timeout waiting for server socket buffer flush",
    "kelp barnacle urchin anemone squid reef index merge failed segment posting column buffer limit hit while compacting phrase prefix dictionary terms",
    "haskell ocaml swift ruby parser error unexpected phrase prefix token in query filter clause at window offset cursor while resolving author handle",
];

/// one query per iteration, cycling through `queries`
fn bench_queries(bencher: Bencher, corpus: &Corpus, queries: &[String]) {
    let next = Cell::new(0);
    bencher
        .with_inputs(|| {
            let i = next.replace(next.get() + 1);
            &queries[i % queries.len()]
        })
        .bench_local_values(|q| RUNTIME.block_on(corpus.query(q)));
}

fn bench_request(bencher: Bencher, request: SearchRequest) {
    let corpus = corpus(1.0);
    bencher
        .with_inputs(|| request.clone())
        .bench_local_values(|request| RUNTIME.block_on(corpus.run(request)));
}

mod phases {
    use super::*;

    #[divan::bench]
    fn parse(bencher: Bencher) {
        bencher.bench(|| bobbin_query::parse(black_box(&BOTNET_MEDIAN)));
    }

    #[divan::bench]
    fn build_request(bencher: Bencher) {
        let corpus = corpus(1.0);
        bencher.bench_local(|| repo_request(&corpus.languages, black_box(&BOTNET_MEDIAN)));
    }

    #[divan::bench]
    fn search(bencher: Bencher) {
        let request = repo_request(&corpus(1.0).languages, &BOTNET_MEDIAN).expect("request");
        bench_request(bencher, request);
    }

    #[divan::bench]
    fn end_to_end(bencher: Bencher) {
        let corpus = corpus(1.0);
        bencher.bench_local(|| RUNTIME.block_on(corpus.query(black_box(&BOTNET_MEDIAN))));
    }
}

#[derive(Clone, Copy, Debug)]
enum Part {
    BotnetText,
    BotnetTextNoPrefix,
    BotnetLanguages,
    BotnetLanguagesRanked,
    RustWithoutTypeScript,
    Rust,
    RustServer,
    TicketsKelpOpen,
    TicketIssues,
}

const PARTS: &[Part] = &[
    Part::BotnetText,
    Part::BotnetTextNoPrefix,
    Part::BotnetLanguages,
    Part::BotnetLanguagesRanked,
    Part::RustWithoutTypeScript,
    Part::Rust,
    Part::RustServer,
    Part::TicketsKelpOpen,
    Part::TicketIssues,
];

impl Part {
    fn request(self, corpus: &Corpus) -> SearchRequest {
        let repo_query = |q: &str| repo_request(&corpus.languages, q).expect("request");
        let tickets = |text: Vec<TextTerm>, facet: FacetKind| SearchRequest {
            state_counts: true,
            ..page(
                text,
                SearchFilters {
                    nsid: Some(nsid_static(TICKET)),
                    repo: Some(corpus.sample_repo.clone()),
                    facets: vec![Facet::is(facet)],
                    ..SearchFilters::default()
                },
            )
        };
        let mut botnet = repo_query(&BOTNET_MEDIAN);
        match self {
            Self::BotnetText => SearchRequest {
                filters: repo_filters(Vec::new()),
                ..botnet
            },
            Self::BotnetTextNoPrefix => {
                botnet.text.iter_mut().for_each(|t| t.prefix = false);
                SearchRequest {
                    filters: repo_filters(Vec::new()),
                    ..botnet
                }
            }
            Self::BotnetLanguages => SearchRequest {
                text: Vec::new(),
                sort: Sort::CreatedDesc,
                ..botnet
            },
            Self::BotnetLanguagesRanked => SearchRequest {
                text: Vec::new(),
                sort: Sort::Relevance,
                ..botnet
            },
            Self::RustWithoutTypeScript => repo_query("rust -language:TypeScript"),
            Self::Rust => repo_query("rust"),
            Self::RustServer => repo_query("rust server"),
            Self::TicketsKelpOpen => tickets(
                vec![TextTerm {
                    text: "kelp".into(),
                    negated: false,
                    prefix: true,
                }],
                FacetKind::State(vec![TicketState::Open]),
            ),
            Self::TicketIssues => tickets(Vec::new(), FacetKind::Kind(vec![TicketKind::Issue])),
        }
    }
}

/// one part of the median botnet query, or an ordinary query to compare it with
#[divan::bench(args = PARTS)]
fn part(bencher: Bencher, part: Part) {
    bench_request(bencher, part.request(corpus(1.0)));
}

mod scaling {
    use super::*;

    #[divan::bench(args = [1, 2, 4, 8, 16, 32, 60])]
    fn lang_terms(bencher: Bencher, n: usize) {
        let q = botnet_query(&mut Rng(n as u64), n, 0);
        bench_queries(bencher, corpus(1.0), &[q]);
    }

    #[divan::bench(args = [1, 2, 4, 8, 16, 32, 60])]
    fn distinct_prefixes(bencher: Bencher, n: usize) {
        bench_queries(bencher, corpus(1.0), &[super::distinct_prefixes(n, 0)]);
    }

    /// `language:A,B,...` over the n most common languages
    #[divan::bench(args = [1, 2, 4, 8, 16])]
    fn language_values(bencher: Bencher, n: usize) {
        let names: Vec<_> = TOP_LANGUAGES[..n].iter().map(|(name, _)| *name).collect();
        let q = format!("language:{}", names.join(","));
        bench_queries(bencher, corpus(1.0), &[q]);
    }

    #[divan::bench(args = [10, 100, 1_000, 2_788, 7_000, 14_000])]
    fn repo_facet_dids(bencher: Bencher, n: usize) {
        let dids = (0..n).map(repo_did).collect();
        let request = page(
            Vec::new(),
            repo_filters(vec![Facet::is(FacetKind::Repo(dids))]),
        );
        bench_request(bencher, request);
    }

    #[divan::bench(args = [0.25, 0.5, 1.0, 2.0])]
    fn botnet_index_size(bencher: Bencher, scale: f64) {
        bench_queries(bencher, corpus(scale), &Workload::Botnet.queries());
    }
}

/// one query at a time
#[divan::bench(args = WORKLOADS)]
fn latency(bencher: Bencher, workload: Workload) {
    bench_queries(bencher, corpus(1.0), &workload.queries());
}

/// the whole workload in flight at once on the 2-thread runtime
#[divan::bench(args = WORKLOADS)]
fn throughput(bencher: Bencher, workload: Workload) {
    let corpus = corpus(1.0);
    let queries: &'static [String] = workload.queries().leak();
    bencher
        .counter(ItemsCount::new(queries.len()))
        .bench_local(|| {
            RUNTIME.block_on(async {
                let mut set = JoinSet::new();
                for q in queries {
                    set.spawn(corpus.query(q));
                }
                set.join_all().await
            })
        });
}
