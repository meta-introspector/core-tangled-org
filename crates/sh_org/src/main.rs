//! Mirrors the `sh.tangled.*` half of the network into SQLite and converts it to
//! `org.tangled.*`:
//!
//!   1. ingest  - tail hydrant into `records`, for the whole run
//!   2. migrate - once the stream goes quiet, turn pending records into `migrated`
//!   3. seed    - write `migrated` to the liar PDS and the foster knot, alongside phase 2

mod appview;
mod config;
mod facts;
mod ingest;
mod knot;
mod legacy;
mod migrate;
mod ping;
mod schedule;
mod seed;
mod store;

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tracing::{error, info, warn};

use config::Config;
use ingest::Msg;
use schedule::Scheduler;
use store::Store;

const RECONNECT_MIN: Duration = Duration::from_millis(500);
const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// a gap this long on a connected stream means phase 1 has drained the backlog
const CATCH_UP_IDLE: i64 = 30;
const STATS_INTERVAL: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    // a panic on any worker thread would otherwise leave the process running with a dead
    // ingest or migrate path, quietly draining the queue into nothing
    let panicked = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        panicked(info);
        std::process::exit(1);
    }));

    let config = Arc::new(Config::from_env());
    facts::load(&config)?;
    ping::init(&config.ping_url);

    let mut store = Store::open(&config.db)?;
    let stored = store.cursor();
    let mut cursor = config.cursor.or(stored).unwrap_or(0);
    info!(db = %config.db.display(), stored, cursor, "opened record store");

    let requeued = store.requeue(&facts::patch_tips())?;
    info!(
        unauthorized = requeued.unauthorized,
        patchless = requeued.patchless,
        accounts = requeued.accounts,
        "requeued for this run"
    );
    let scheduler = Arc::new(Mutex::new(Scheduler::load(&store)?));
    info!(stats = ?scheduler.lock().expect("scheduler").stats(), "loaded phase 2 queue");

    let (ops, rx) = unbounded_channel();
    std::thread::spawn({
        let scheduler = scheduler.clone();
        move || ingest::writer(store, rx, scheduler)
    });

    // unix seconds of the last thing hydrant said, or 0 while the socket is down
    let live = Arc::new(AtomicI64::new(0));
    std::thread::spawn({
        let (config, live, ops) = (config.clone(), live.clone(), ops.clone());
        move || {
            if let Err(error) = start_migration(&config, &scheduler, &ops, &live) {
                error!(%error, "phase 2 could not start");
                std::process::exit(1);
            }
        }
    });

    let mut backoff = RECONNECT_MIN;
    loop {
        match ingest::session(&config.hydrant_url, &mut cursor, &ops, &live).await {
            Ok(frames) if frames > 0 => backoff = RECONNECT_MIN,
            Ok(_) => warn!("hydrant closed without delivering a frame"),
            Err(error) => warn!(%error, "hydrant session ended"),
        }
        live.store(0, Ordering::Relaxed);
        info!(cursor, ?backoff, "reconnecting");
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(RECONNECT_MAX);
    }
}

/// Waits for phase 1 to catch up, loads appview's records, and starts phases 2 and 3.
fn start_migration(
    config: &Config,
    scheduler: &Arc<Mutex<Scheduler>>,
    ops: &UnboundedSender<Msg>,
    live: &AtomicI64,
) -> anyhow::Result<()> {
    wait_caught_up(live);
    info!("hydrant stream is quiet. loading missing records from appview DB");
    match &config.appview_db {
        Some(path) => appview::load(path, ops)?,
        None => warn!("APPVIEW_DB is unset, skipping appview records"),
    }

    if !confirmed(config) {
        warn!("migration declined, phase 1 keeps running on its own");
        return Ok(());
    }
    if let Some(path) = &config.appview_db {
        let raised = Store::open(&config.db)?.raise_ticket_ids(&appview::ticket_ids(path)?)?;
        info!(raised, "raised ticket counters past appview's");
    }

    migrate::spawn(&config.db, config.workers, scheduler)?;
    let pinger = Store::open(&config.db)?;
    std::thread::spawn({
        let (base, scheduler) = (config.ping_url.clone(), scheduler.clone());
        move || ping::worker(pinger, &base, scheduler)
    });
    // phase 3 starts with phase 2: every `migrated` row is seedable once `finish()` commits it
    if let Err(error) = seed::spawn(&config.db, config.seed.as_ref()) {
        error!(%error, "phase 3 could not start");
    }
    let reporter = Store::open(&config.db)?;
    let scheduler = scheduler.clone();
    std::thread::spawn(move || report(reporter, scheduler));
    Ok(())
}

/// hydrant replays its backlog without pausing, so a long gap means there is none left.
/// `live` is 0 while the socket is down, which keeps an outage mid-backfill from reading as
/// caught up.
fn wait_caught_up(live: &AtomicI64) {
    loop {
        let last = live.load(Ordering::Relaxed);
        if last != 0 && now() - last >= CATCH_UP_IDLE {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn confirmed(config: &Config) -> bool {
    if config.auto_migrate {
        info!("backfill complete. SH_ORG_AUTO_MIGRATE=1, starting migration");
        return true;
    }
    info!("backfill complete. press y to start migration");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y")
}

fn report(store: Store, scheduler: Arc<Mutex<Scheduler>>) {
    loop {
        std::thread::sleep(STATS_INTERVAL);
        let s = scheduler.lock().expect("scheduler").stats();
        info!(
            ready = s.ready,
            waiting = s.waiting,
            in_flight = s.in_flight,
            retrying = s.retrying,
            blocked = s.blocked,
            "scheduler"
        );
        let c = match store.counts() {
            Ok(c) => c,
            Err(error) => {
                warn!(%error, "counting the task queue failed");
                continue;
            }
        };
        info!(
            pending = c.pending,
            retrying = c.retrying,
            migrated = c.migrated,
            failed = c.failed,
            malformed = c.malformed,
            skipped = c.skipped,
            deleted = c.deleted,
            org_records = c.org_records,
            "records"
        );
        info!(
            seeded = c.seeded,
            accounts_pending = c.accounts_pending,
            accounts_seeding = c.accounts_seeding,
            accounts_done = c.accounts_done,
            accounts_failed = c.accounts_failed,
            "seed"
        );
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
