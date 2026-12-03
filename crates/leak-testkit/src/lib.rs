//! checks that a private repo answers anyone but its members exactly like a repo that doesn't
//! exist, over every route a service serves, for every caller a service hands it

mod lexicon;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde_json::{Map, Value};

pub use lexicon::Lexicons;
use lexicon::{Field, Kind};

/// past this many repo slots a route needs a list hint or a skip, or the pairs explode
const MAX_SLOTS: usize = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Method {
    Get,
    Post,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub nsid: String,
    pub method: Method,
    pub query: Vec<(String, String)>,
    pub body: Option<Value>,
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn bearer(&mut self, token: &str) {
        self.header("authorization", &format!("Bearer {token}"));
    }

    pub fn header(&mut self, name: &str, value: &str) {
        self.headers.push((name.to_owned(), value.to_owned()));
    }

    pub fn query(&mut self, name: &str, value: &str) {
        self.query.push((name.to_owned(), value.to_owned()));
    }

    /// a query param, or a top level string field of the body
    pub fn param(&self, name: &str) -> Option<String> {
        self.query
            .iter()
            .find_map(|(key, value)| (key == name).then(|| value.clone()))
            .or_else(|| Some(self.body.as_ref()?[name].as_str()?.to_owned()))
    }
}

/// `repo` is the private repo a request is about, or its stand-in in the twin
pub struct For<'a> {
    pub nsid: &'a str,
    pub repo: &'a str,
}

type Dress = Box<dyn Fn(&mut Request, &For<'_>) + Send + Sync>;
type Wrap = Box<dyn Fn(&Request) -> Request + Send + Sync>;
type Names = dyn Fn(&str) -> String + Send + Sync;
type Probe = Box<dyn Fn() -> Pin<Box<dyn Future<Output = Footprint> + Send>> + Send + Sync>;

pub type Footprint = BTreeMap<String, usize>;

pub struct Caller {
    name: String,
    dress: Dress,
}

impl Caller {
    pub fn new(name: &str, dress: impl Fn(&mut Request, &For<'_>) + Send + Sync + 'static) -> Self {
        Self {
            name: name.to_owned(),
            dress: Box::new(dress),
        }
    }
}

pub struct Pool {
    /// no caller in the pool is a member of it
    pub private: String,
    /// private too, the callers that hold a credential for one hold it for this
    pub own: Option<String>,
    pub public: String,
    pub made_up: String,
    /// another one, standing in for the private repo in every twin. it has to be as long as
    /// the private one because lengths in an answer have to match
    pub twin: String,
    /// the owner's own did, for fields that point to a user
    pub user: Option<String>,
}

pub struct Service {
    base: String,
    lexicons: Lexicons,
    pool: Pool,
    owner: Caller,
    members: Vec<Caller>,
    unclaimed: bool,
    callers: Vec<Caller>,
    values: HashMap<String, Value>,
    slots: HashMap<String, String>,
    names: Option<Box<Names>>,
    omits: HashMap<String, ()>,
    canaries: Vec<String>,
    lists: HashMap<String, usize>,
    served: Vec<String>,
    skips: BTreeMap<String, String>,
    quiet: BTreeMap<String, String>,
    refused: BTreeMap<String, String>,
    published: BTreeMap<String, String>,
    wrappers: Vec<(String, Wrap)>,
    variants: Vec<(String, String, Wrap)>,
    fallback: fn(u16, &[u8]) -> bool,
    probe: Option<Probe>,
}

#[derive(Clone, Copy, Debug)]
enum Order {
    Cold,
    AfterOwner,
}

#[derive(Debug, PartialEq, Eq)]
struct Answer {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub requests: usize,
    pub checked: Vec<String>,
    pub skipped: Vec<String>,
    pub failures: Vec<String>,
}

impl Report {
    pub fn assert_clean(&self) {
        if self.failures.is_empty() {
            return;
        }
        let mut message = format!(
            "{} failures over {} requests\n",
            self.failures.len(),
            self.requests
        );
        for failure in self.failures.iter().take(20) {
            let _ = writeln!(message, "\n{failure}");
        }
        panic!("{message}");
    }
}

impl Service {
    /// `owner` is a member of the private repo, the not vacuous check needs it. `served` is
    /// every xrpc nsid the router has, read off whatever the router is built from, since a
    /// router can't be asked for its routes
    pub fn new(
        base: &str,
        lexicons: Lexicons,
        pool: Pool,
        owner: Caller,
        served: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let mut served: Vec<String> = served.into_iter().map(Into::into).collect();
        served.sort();
        assert_eq!(
            pool.private.len(),
            pool.twin.len(),
            "the twin has to be as long as the private repo"
        );
        assert_ne!(pool.twin, pool.made_up);
        Self {
            base: base.trim_end_matches('/').to_owned(),
            lexicons,
            pool,
            owner,
            members: Vec::new(),
            unclaimed: false,
            callers: Vec::new(),
            values: HashMap::new(),
            slots: HashMap::new(),
            names: None,
            omits: HashMap::new(),
            canaries: Vec::new(),
            lists: HashMap::new(),
            served,
            skips: BTreeMap::new(),
            quiet: BTreeMap::new(),
            refused: BTreeMap::new(),
            published: BTreeMap::new(),
            wrappers: Vec::new(),
            variants: Vec::new(),
            fallback: |status, body| status == 404 && body.is_empty(),
            probe: None,
        }
    }

    /// nobody reads a snapshot before its claim is verified
    pub fn unclaimed(mut self) -> Self {
        self.unclaimed = true;
        self
    }

    pub fn caller(mut self, caller: Caller) -> Self {
        self.callers.push(caller);
        self
    }

    pub fn member(mut self, caller: Caller) -> Self {
        self.members.push(caller);
        self
    }

    /// a value for a field that doesn't hold a repo. `field` is a name, a dotted body path, or
    /// `nsid#field` for one route
    pub fn value(mut self, field: &str, value: Value) -> Self {
        self.values.insert(field.to_owned(), value);
        self
    }

    /// a field that points to the repo some other way than its did, `{repo}` for the did,
    /// `{name}` for the repo's name and `{user}` for `Pool::user`. one slot per entry of an
    /// array, and none when the template only points to the user
    pub fn slot(mut self, field: &str, template: &str) -> Self {
        self.slots.insert(field.to_owned(), template.to_owned());
        self
    }

    /// each pool repo's name, for `{name}` in a slot. the twin's has to be as long as the
    /// private repo's
    pub fn names(mut self, names: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        self.names = Some(Box::new(names));
        self
    }

    /// a did field for a user, filled with `Pool::user` instead of a repo
    pub fn user(self, field: &str) -> Self {
        self.slot(field, "{user}")
    }

    pub fn omit(mut self, field: &str) -> Self {
        self.omits.insert(field.to_owned(), ());
        self
    }

    /// text only the private repo holds. no non-member answer may carry it, and some answer
    /// to the owner has to
    pub fn canary(mut self, text: &str) -> Self {
        self.canaries.push(text.to_owned());
        self
    }

    /// how many repos a list field carries, one if not given
    pub fn list(mut self, field: &str, entries: usize) -> Self {
        self.lists.insert(field.to_owned(), entries);
        self
    }

    /// the lexicon of a served route whose lexicon lives somewhere else
    pub fn lexicon(mut self, doc: Value) -> Self {
        self.lexicons.add(doc);
        self
    }

    pub fn skip(mut self, nsid: &str, reason: &str) -> Self {
        self.skips.insert(nsid.to_owned(), reason.to_owned());
        self
    }

    /// checked like any route, but the owner's answer is allowed to not depend on the repo
    pub fn nothing_private(mut self, nsid: &str, reason: &str) -> Self {
        self.quiet.insert(nsid.to_owned(), reason.to_owned());
        self
    }

    /// checked like any route, but the owner's answer may be a refusal, as long as it isn't
    /// the made up repo's
    pub fn owner_refused(mut self, nsid: &str, reason: &str) -> Self {
        self.refused.insert(nsid.to_owned(), reason.to_owned());
        self
    }

    /// checked like any route, but the private repo's did may show up in its answers, since
    /// someone published a record that mentions it. every other canary still holds
    pub fn published(mut self, nsid: &str, reason: &str) -> Self {
        self.published.insert(nsid.to_owned(), reason.to_owned());
        self
    }

    /// a route that runs a query inside its own request. every query's requests go through it
    /// too, which checks it in place of a lexicon
    pub fn wrapper(
        mut self,
        nsid: &str,
        wrap: impl Fn(&Request) -> Request + Send + Sync + 'static,
    ) -> Self {
        self.wrappers.push((nsid.to_owned(), Box::new(wrap)));
        self
    }

    pub fn variant(
        mut self,
        nsid: &str,
        label: &str,
        change: impl Fn(&Request) -> Request + Send + Sync + 'static,
    ) -> Self {
        self.variants
            .push((nsid.to_owned(), label.to_owned(), Box::new(change)));
        self
    }

    /// `probe` returns running upstream counts because extra calls leak private repos by timing
    pub fn footprint<F>(mut self, probe: impl Fn() -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Footprint> + Send + 'static,
    {
        self.probe = Some(Box::new(move || Box::pin(probe())));
        self
    }

    /// what the router answers for a route it doesn't have
    pub fn fallback(mut self, fallback: fn(u16, &[u8]) -> bool) -> Self {
        self.fallback = fallback;
        self
    }

    pub async fn check(&self) -> Report {
        if let Some(names) = &self.names {
            let (private, twin) = (names(&self.pool.private), names(&self.pool.twin));
            assert_eq!(
                private.len(),
                twin.len(),
                "the twin's name has to be as long as the private repo's"
            );
            assert_ne!(private, twin);
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .unwrap();
        let mut run = Run {
            service: self,
            client,
            report: Report::default(),
            seen: BTreeSet::new(),
            shown: BTreeSet::new(),
        };
        run.all().await;
        run.report
    }

    fn lookup<'a, T>(map: &'a HashMap<String, T>, nsid: &str, field: &str) -> Option<&'a T> {
        let leaf = field.rsplit('.').next().unwrap_or(field);
        map.get(&format!("{nsid}#{field}"))
            .or_else(|| map.get(field))
            .or_else(|| map.get(leaf))
    }

    fn pool(&self) -> Vec<(&'static str, &str)> {
        let mut pool = vec![("P", self.pool.private.as_str())];
        if let Some(own) = &self.pool.own {
            pool.push(("OWN", own));
        }
        pool.push(("PUB", &self.pool.public));
        pool.push(("G", &self.pool.made_up));
        pool
    }
}

/// a route's request with its repo slots still open
struct Shape {
    nsid: String,
    method: Method,
    fields: Vec<Field>,
    slots: usize,
}

struct Run<'a> {
    service: &'a Service,
    client: reqwest::Client,
    report: Report,
    /// what some answer to the owner carried
    seen: BTreeSet<String>,
    /// published routes that showed a non-member the private repo's did
    shown: BTreeSet<String>,
}

enum Fill<'a> {
    /// with how many slots it takes
    Template(&'a str, usize),
    Value(&'a Value),
    Missing(&'static str),
    Absent,
}

impl<'a> Run<'a> {
    async fn all(&mut self) {
        let service = self.service;
        let mut probed = Vec::new();
        for (nsid, method) in service.lexicons.routes() {
            if self.serves(&nsid, method).await {
                probed.push(nsid);
            }
        }
        for nsid in &service.served {
            let serves = match service.lexicons.method(nsid) {
                Some(_) => probed.contains(nsid),
                None => {
                    self.serves(nsid, Method::Get).await || self.serves(nsid, Method::Post).await
                }
            };
            if !serves {
                self.fail(format!(
                    "{nsid} is in the served list but the router answers it like a route it \
                     doesn't have"
                ));
            }
        }
        for nsid in probed {
            if !service.served.contains(&nsid) {
                self.fail(format!("{nsid} is served but missing from the served list"));
            }
        }
        let listed = service.skips.keys().chain(service.quiet.keys());
        let listed = listed.chain(service.refused.keys());
        let listed = listed.chain(service.wrappers.iter().map(|(nsid, _)| nsid));
        let listed = listed.chain(service.variants.iter().map(|(nsid, _, _)| nsid));
        for listed in listed.chain(service.published.keys()) {
            if !service.served.contains(listed) {
                self.fail(format!(
                    "{listed} is listed but the service doesn't serve it"
                ));
            }
        }
        for nsid in &service.served {
            if service.wrappers.iter().any(|(wrapper, _)| wrapper == nsid) {
                self.report.checked.push(nsid.clone());
                continue;
            }
            if service.skips.contains_key(nsid) {
                self.report.skipped.push(nsid.clone());
                continue;
            }
            let (Some(method), Some(fields)) =
                (service.lexicons.method(nsid), service.lexicons.fields(nsid))
            else {
                self.fail(format!(
                    "{nsid} has no lexicon, hand its lexicon over or skip it with a reason"
                ));
                continue;
            };
            let slots = fields.iter().map(|field| self.slots_of(nsid, field)).sum();
            let shape = Shape {
                nsid: nsid.clone(),
                method,
                fields,
                slots,
            };
            if self.route(&shape).await {
                self.report.checked.push(nsid.clone());
            }
        }
        for (nsid, reason) in &service.published {
            if !self.shown.contains(nsid) && !service.skips.contains_key(nsid) {
                self.fail(format!(
                    "{nsid} is listed as published ({reason}) but no answer to a non-member \
                     shows the private repo's did"
                ));
            }
        }
        for canary in &service.canaries {
            if !service.unclaimed && !self.seen.contains(canary) {
                self.fail(format!(
                    "the canary {canary:?} never reached the owner, so nothing shows the private \
                     repo holds it"
                ));
            }
        }
    }

    /// an empty request, to tell a route from the router's fallback
    async fn serves(&mut self, nsid: &str, method: Method) -> bool {
        let probe = Request {
            nsid: nsid.to_owned(),
            method,
            query: Vec::new(),
            body: (method == Method::Post).then(|| Value::Object(Map::new())),
            headers: Vec::new(),
        };
        let answer = self.send(&probe).await;
        !(self.service.fallback)(answer.status, &answer.body)
    }

    fn fill(&self, nsid: &str, field: &Field) -> Fill<'a> {
        let service = self.service;
        let path = field.path.as_str();
        if Service::lookup(&service.omits, nsid, path).is_some() {
            return Fill::Absent;
        }
        let entries = || {
            Service::lookup(&service.lists, nsid, path)
                .copied()
                .unwrap_or(1)
        };
        if let Some(template) = Service::lookup(&service.slots, nsid, path) {
            let names_a_repo = template.contains("{repo}") || template.contains("{name}");
            let slots = match (names_a_repo, field.array) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => entries(),
            };
            return Fill::Template(template, slots);
        }
        if let Some(value) = Service::lookup(&service.values, nsid, path) {
            return Fill::Value(value);
        }
        match field.kind {
            Kind::Repo => Fill::Template("{repo}", 1),
            Kind::Repos => Fill::Template("{repo}", entries()),
            Kind::RepoUri => Fill::Missing("a slot template"),
            Kind::Other if field.required => Fill::Missing("a value"),
            Kind::Other => Fill::Absent,
        }
    }

    fn slots_of(&self, nsid: &str, field: &Field) -> usize {
        match self.fill(nsid, field) {
            Fill::Template(_, slots) => slots,
            _ => 0,
        }
    }

    /// false when the route couldn't be checked, after recording why
    async fn route(&mut self, shape: &Shape) -> bool {
        let service = self.service;
        let nsid = shape.nsid.as_str();
        if shape.slots == 0 {
            return self.scanned(shape).await;
        }
        if shape.slots > MAX_SLOTS {
            self.fail(format!(
                "{nsid} has {} repo slots, bound it with a list hint or skip it",
                shape.slots
            ));
            return false;
        }
        let pool = service.pool();
        let private = service.pool.private.as_str();
        let stand_in = service.pool.twin.as_str();
        let mut pairs = Vec::new();
        for assignment in assignments(&pool, shape.slots) {
            let twin = twin(&assignment, stand_in);
            let Some(request) = self.build(shape, &assignment) else {
                return false;
            };
            let twin_request = self.build(shape, &twin).unwrap();
            let names: Vec<_> = assignment.iter().map(|(name, _)| *name).collect();
            pairs.push((names, request, twin_request));
        }

        // cold goes first, the owner's own requests warm whatever the service caches
        for (names, request, twin_request) in &pairs {
            self.pair(nsid, names, Order::Cold, request, twin_request)
                .await;
        }
        if service.unclaimed {
            return true;
        }
        let all_private = vec![("P", private); shape.slots];
        let owned = self.build(shape, &all_private).unwrap();
        let twin_request = self.build(shape, &twin(&all_private, stand_in)).unwrap();
        let theirs = self.dressed(&service.owner, &owned, private).await;
        let missing = self.dressed(&service.owner, &twin_request, stand_in).await;
        let differs = theirs != self.back(missing);
        match (differs, service.quiet.get(nsid)) {
            (false, None) => self.fail(format!(
                "{nsid}: the owner's answer for the private repo is the same as for a made up \
                 one, so nothing here is checked. list it as nothing private with a reason"
            )),
            (true, Some(reason)) => self.fail(format!(
                "{nsid} is listed as nothing private ({reason}) but the owner's answer depends on \
                 the repo"
            )),
            _ => {}
        }
        let reached = (200..400).contains(&theirs.status);
        match (reached, service.refused.get(nsid)) {
            (false, None) if !service.quiet.contains_key(nsid) => self.fail(format!(
                "{nsid}: the owner gets {} for the private repo, so no request reaches its data. \
                 fix the values or list it as owner refused with a reason",
                theirs.status
            )),
            (true, Some(reason)) => self.fail(format!(
                "{nsid} is listed as owner refused ({reason}) but the owner gets {}",
                theirs.status
            )),
            _ => {}
        }
        if !service.quiet.contains_key(nsid) {
            for member in &service.members {
                self.alike(nsid, member, &owned, private).await;
            }
        }
        for (names, request, twin_request) in &pairs {
            self.pair(nsid, names, Order::AfterOwner, request, twin_request)
                .await;
        }
        true
    }

    async fn alike(&mut self, nsid: &str, member: &Caller, request: &Request, private: &str) {
        let owner = &self.service.owner;
        let mut answers = None;
        for _ in 0..2 {
            let owners = self.dressed(owner, request, private).await;
            let theirs = self.dressed(member, request, private).await;
            // fresh tokens and timestamps change between calls
            let again = self.dressed(owner, request, private).await;
            let differs = match owners == again {
                true => theirs != owners,
                false => theirs.status != owners.status,
            };
            answers = differs.then_some((theirs, owners));
            if answers.is_none() {
                break;
            }
        }
        if let Some((theirs, owners)) = answers {
            self.fail(format!(
                "{nsid}: {} gets another answer than the owner\n{}",
                member.name,
                diff(
                    &(theirs, Footprint::new()),
                    &(owners, Footprint::new()),
                    ["them", "the owner"]
                )
            ));
        }
    }

    async fn pair(
        &mut self,
        nsid: &str,
        names: &[&str],
        order: Order,
        request: &Request,
        twin_request: &Request,
    ) {
        let service = self.service;
        let (private, stand_in) = (service.pool.private.as_str(), service.pool.twin.as_str());
        let warm = matches!(order, Order::AfterOwner);
        let asks = self.wrapped(nsid, request);
        for ((label, ask), (_, twin_ask)) in asks.into_iter().zip(self.wrapped(nsid, twin_request))
        {
            for caller in Self::denied_callers(service) {
                // an answer may carry the time, which is why a pair has to differ twice to count
                let mut answers = None;
                let mut heard = Vec::new();
                for _ in 0..2 {
                    if warm {
                        self.dressed(&service.owner, request, private).await;
                    }
                    let asked = self.costed(caller, &ask, private).await;
                    if warm {
                        self.dressed(&service.owner, twin_request, stand_in).await;
                    }
                    let made = self.costed(caller, &twin_ask, stand_in).await;
                    heard.extend(self.canaries_in(&asked.0, &ask));
                    heard.extend(self.canaries_in(&made.0, &twin_ask));
                    let made = (self.back(made.0), made.1);
                    answers = (asked != made).then_some((asked, made));
                    if answers.is_none() {
                        break;
                    }
                }
                if let Some((asked, made)) = answers {
                    self.fail(format!(
                        "{label}: {} tells the private repo from a made up one\n  slots: \
                         {names:?}\n  order: {order:?}\n{}",
                        caller.name,
                        diff(&asked, &made, ["the private repo", "the made up one"])
                    ));
                }
                self.heard(nsid, &label, caller, names, order, heard);
            }
        }
    }

    fn denied_callers(service: &Service) -> impl Iterator<Item = &Caller> {
        service.callers.iter().chain(
            service
                .unclaimed
                .then_some(&service.owner)
                .into_iter()
                .chain(service.members.iter().filter(|_| service.unclaimed)),
        )
    }

    /// a route without a repo slot has nothing to swap and is checked for canaries alone
    async fn scanned(&mut self, shape: &Shape) -> bool {
        let service = self.service;
        let private = service.pool.private.as_str();
        let Some(request) = self.build(shape, &[]) else {
            return false;
        };
        for (label, ask) in self.wrapped(&shape.nsid, &request) {
            for order in [Order::Cold, Order::AfterOwner] {
                if service.unclaimed && matches!(order, Order::AfterOwner) {
                    continue;
                }
                for caller in Self::denied_callers(service) {
                    if matches!(order, Order::AfterOwner) {
                        self.dressed(&service.owner, &request, private).await;
                    }
                    let answer = self.dressed(caller, &ask, private).await;
                    let heard = self.canaries_in(&answer, &ask);
                    self.heard(&shape.nsid, &label, caller, &[], order, heard);
                }
            }
        }
        true
    }

    fn wrapped(&self, nsid: &str, request: &Request) -> Vec<(String, Request)> {
        let mut asks = vec![(nsid.to_owned(), request.clone())];
        for (of, label, change) in &self.service.variants {
            if of == nsid {
                asks.push((format!("{nsid} {label}"), change(request)));
            }
        }
        if request.method == Method::Get {
            for (wrapper, wrap) in &self.service.wrappers {
                asks.push((format!("{nsid} through {wrapper}"), wrap(request)));
            }
        }
        asks
    }

    /// the private repo's did counts too, unless the request mentioned it, since an error may
    /// echo the repo it was asked about
    fn canaries_in(&self, answer: &Answer, request: &Request) -> Vec<String> {
        let carries = |canary: &str| {
            [canary.to_owned(), encoded(canary)].iter().any(|form| {
                answer
                    .body
                    .windows(form.len())
                    .any(|window| window == form.as_bytes())
                    || answer.headers.values().any(|value| value.contains(form))
            })
        };
        let private = self.service.pool.private.as_str();
        let named = request
            .query
            .iter()
            .any(|(_, value)| value.contains(private))
            || request
                .body
                .as_ref()
                .is_some_and(|body| body.to_string().contains(private));
        let mut heard: Vec<String> = self
            .service
            .canaries
            .iter()
            .filter(|canary| carries(canary))
            .cloned()
            .collect();
        if !named && carries(private) {
            heard.push(private.to_owned());
        }
        heard
    }

    /// `label` says how the route was asked, through a wrapper or not
    fn heard(
        &mut self,
        nsid: &str,
        label: &str,
        caller: &Caller,
        names: &[&str],
        order: Order,
        mut heard: Vec<String>,
    ) {
        heard.sort();
        heard.dedup();
        if self.service.published.contains_key(nsid) {
            let private = &self.service.pool.private;
            if heard.contains(private) {
                self.shown.insert(nsid.to_owned());
            }
            heard.retain(|canary| canary != private);
        }
        for canary in heard {
            self.fail(format!(
                "{label}: {} got {canary:?}, which only the private repo holds\n  slots: \
                 {names:?}\n  order: {order:?}",
                caller.name
            ));
        }
    }

    /// the twin's answer as it would read for the private repo
    fn back(&self, answer: Answer) -> Answer {
        let pool = &self.service.pool;
        let mut pairs = vec![(pool.twin.clone(), pool.private.clone())];
        if let Some(names) = &self.service.names {
            pairs.push((names(&pool.twin), names(&pool.private)));
        }
        pairs.into_iter().fold(answer, |answer, (twin, private)| {
            let answer = swapped(answer, &encoded(&twin), &encoded(&private));
            swapped(answer, &twin, &private)
        })
    }

    /// `None` after recording why, when a value the route needs isn't given
    fn build(&mut self, shape: &Shape, assignment: &[(&str, &str)]) -> Option<Request> {
        let nsid = shape.nsid.as_str();
        let mut slots = assignment.iter().map(|(_, did)| *did);
        let mut query = Vec::new();
        let mut body = Map::new();
        let mut missing = Vec::new();
        for field in &shape.fields {
            let value = match self.fill(nsid, field) {
                Fill::Template(template, count) => {
                    let entries: Result<Vec<_>, _> = match count {
                        0 => vec![self.filled(template, None)].into_iter().collect(),
                        _ => slots
                            .by_ref()
                            .take(count)
                            .map(|repo| self.filled(template, Some(repo)))
                            .collect(),
                    };
                    let entries = match entries {
                        Ok(entries) => entries,
                        Err(what) => {
                            missing.push(format!("{what} for {}", field.path));
                            continue;
                        }
                    };
                    if field.array {
                        Value::from(entries)
                    } else {
                        Value::from(entries.into_iter().next().unwrap())
                    }
                }
                Fill::Value(value) => value.clone(),
                Fill::Missing(what) => {
                    missing.push(format!("{what} for {}", field.path));
                    continue;
                }
                Fill::Absent => continue,
            };
            match shape.method {
                Method::Get => query.extend(as_query(&field.path, &value)),
                Method::Post => insert(&mut body, &field.path, value),
            }
        }
        if !missing.is_empty() {
            self.fail(format!("{nsid} needs {}", missing.join(", ")));
            return None;
        }
        Some(Request {
            nsid: nsid.to_owned(),
            method: shape.method,
            query,
            body: (shape.method == Method::Post).then_some(Value::Object(body)),
            headers: Vec::new(),
        })
    }

    /// `Err` says what the template needs that the service didn't give
    fn filled(&self, template: &str, repo: Option<&str>) -> Result<String, &'static str> {
        let service = self.service;
        let mut filled = template.to_owned();
        if let Some(repo) = repo {
            filled = filled.replace("{repo}", repo);
        }
        if filled.contains("{name}") {
            let names = service.names.as_ref().ok_or("names")?;
            filled = filled.replace("{name}", &names(repo.unwrap()));
        }
        if filled.contains("{user}") {
            let user = service.pool.user.as_deref().ok_or("a pool user")?;
            filled = filled.replace("{user}", user);
        }
        Ok(filled)
    }

    async fn dressed(&mut self, caller: &Caller, request: &Request, repo: &str) -> Answer {
        let mut request = request.clone();
        let nsid = request.nsid.clone();
        (caller.dress)(&mut request, &For { nsid: &nsid, repo });
        let answer = self.send(&request).await;
        if std::ptr::eq(caller, &self.service.owner) {
            let heard = self.canaries_in(&answer, &request);
            self.seen.extend(heard);
        }
        answer
    }

    async fn costed(
        &mut self,
        caller: &Caller,
        request: &Request,
        repo: &str,
    ) -> (Answer, Footprint) {
        let before = self.footprint().await;
        let answer = self.dressed(caller, request, repo).await;
        let after = self.footprint().await;
        let spent = after
            .into_iter()
            .map(|(upstream, count)| {
                let spent = count - before.get(&upstream).copied().unwrap_or(0);
                (upstream, spent)
            })
            .filter(|(_, spent)| *spent > 0)
            .collect();
        (answer, spent)
    }

    async fn footprint(&self) -> Footprint {
        match &self.service.probe {
            Some(probe) => probe().await,
            None => Footprint::new(),
        }
    }

    async fn send(&mut self, request: &Request) -> Answer {
        self.report.requests += 1;
        let mut url =
            reqwest::Url::parse(&format!("{}/xrpc/{}", self.service.base, request.nsid)).unwrap();
        if !request.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&request.query);
        }
        let mut builder = match request.method {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
        };
        if let Some(body) = &request.body {
            builder = builder
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let response = builder
            .send()
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", request.nsid));
        let status = response.status().as_u16();
        let mut headers = BTreeMap::new();
        for (name, value) in response.headers() {
            if name != "date" {
                let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                headers
                    .entry(name.to_string())
                    .and_modify(|seen: &mut String| {
                        seen.push_str(", ");
                        seen.push_str(&value);
                    })
                    .or_insert(value);
            }
        }
        let body = response
            .bytes()
            .await
            .map(|b| b.to_vec())
            .unwrap_or_default();
        Answer {
            status,
            headers,
            body,
        }
    }

    fn fail(&mut self, failure: String) {
        self.report.failures.push(failure);
    }
}

/// every way to fill the slots from the pool that puts the private repo in at least one
fn assignments<'a>(
    pool: &[(&'static str, &'a str)],
    slots: usize,
) -> Vec<Vec<(&'static str, &'a str)>> {
    let mut all: Vec<Vec<_>> = vec![Vec::new()];
    for _ in 0..slots {
        all = all
            .into_iter()
            .flat_map(|prefix| {
                pool.iter().map(move |entry| {
                    let mut next = prefix.clone();
                    next.push(*entry);
                    next
                })
            })
            .collect();
    }
    all.retain(|assignment| assignment.iter().any(|(name, _)| *name == "P"));
    all
}

fn twin<'a>(
    assignment: &[(&'static str, &'a str)],
    stand_in: &'a str,
) -> Vec<(&'static str, &'a str)> {
    assignment
        .iter()
        .map(|&(name, did)| {
            if name == "P" {
                ("twin", stand_in)
            } else {
                (name, did)
            }
        })
        .collect()
}

/// as it reads in a url, a redirect's location say
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// an error may echo the repo it was asked about
fn swapped(mut answer: Answer, from: &str, to: &str) -> Answer {
    let (from, to) = (from.as_bytes(), to.as_bytes());
    let mut body = Vec::with_capacity(answer.body.len());
    let mut rest = answer.body.as_slice();
    while !rest.is_empty() {
        if rest.starts_with(from) {
            body.extend_from_slice(to);
            rest = &rest[from.len()..];
        } else {
            body.push(rest[0]);
            rest = &rest[1..];
        }
    }
    answer.body = body;
    let (from, to) = (
        String::from_utf8_lossy(from).into_owned(),
        String::from_utf8_lossy(to).into_owned(),
    );
    for value in answer.headers.values_mut() {
        *value = value.replace(&from, &to);
    }
    answer
}

fn as_query(name: &str, value: &Value) -> Vec<(String, String)> {
    match value {
        Value::Array(items) => items.iter().flat_map(|item| as_query(name, item)).collect(),
        Value::String(text) => vec![(name.to_owned(), text.clone())],
        other => vec![(name.to_owned(), other.to_string())],
    }
}

fn insert(body: &mut Map<String, Value>, path: &str, value: Value) {
    match path.split_once('.') {
        Some((head, rest)) => {
            let inner = body
                .entry(head)
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(inner) = inner {
                insert(inner, rest, value);
            }
        }
        None => {
            body.insert(path.to_owned(), value);
        }
    }
}

fn diff(
    (asked, asked_cost): &(Answer, Footprint),
    (made, made_cost): &(Answer, Footprint),
    [this, that]: [&str; 2],
) -> String {
    let mut out = String::new();
    let upstreams: BTreeSet<_> = asked_cost.keys().chain(made_cost.keys()).collect();
    for upstream in upstreams {
        let (a, m) = (asked_cost.get(upstream), made_cost.get(upstream));
        if a != m {
            let _ = writeln!(
                out,
                "  upstream {upstream}: {} requests for {this}, {} for {that}",
                a.unwrap_or(&0),
                m.unwrap_or(&0)
            );
        }
    }
    if asked.status != made.status {
        let _ = writeln!(
            out,
            "  status: {} for {this}, {} for {that}",
            asked.status, made.status
        );
    }
    let names: std::collections::BTreeSet<_> =
        asked.headers.keys().chain(made.headers.keys()).collect();
    for name in names {
        let (a, m) = (asked.headers.get(name), made.headers.get(name));
        if a != m {
            let _ = writeln!(out, "  header {name}: {a:?} vs {m:?}");
        }
    }
    if asked.body != made.body {
        let show = |body: &[u8]| String::from_utf8_lossy(&body[..body.len().min(400)]).into_owned();
        let _ = writeln!(out, "  body for {this}: {}", show(&asked.body));
        let _ = writeln!(out, "  body for {that}: {}", show(&made.body));
    }
    out
}
