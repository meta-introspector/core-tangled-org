use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use bobbin_runtime::MemoryBudget;
use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;
use tikv_jemalloc_ctl::{epoch, stats};

use crate::mem;

// standard linux user_hz for converting `utime` and `stime` into seconds
const TICKS_PER_SECOND: f64 = 100.0;

pub(super) fn observe(meter: &Meter, budget: Option<MemoryBudget>) {
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64());
    meter
        .f64_observable_gauge("process_start_time")
        .with_unit("s")
        .with_description("unix time the process started")
        .with_callback(move |o| o.observe(started, &[]))
        .build();
    meter
        .f64_observable_counter("process_cpu")
        .with_unit("s")
        .with_description("user and system cpu time")
        .with_callback(|o| {
            if let Some(seconds) = cpu_seconds() {
                o.observe(seconds, &[]);
            }
        })
        .build();
    meter
        .u64_observable_gauge("process_resident_memory")
        .with_unit("By")
        .with_description("resident set size")
        .with_callback(|o| {
            if let Some(kib) = status_field("VmRSS:") {
                o.observe(kib * 1024, &[]);
            }
        })
        .build();
    meter
        .u64_observable_gauge("process_threads")
        .with_description("os threads")
        .with_callback(|o| {
            if let Some(threads) = status_field("Threads:") {
                o.observe(threads, &[]);
            }
        })
        .build();
    meter
        .u64_observable_gauge("process_open_fds")
        .with_description("open file descriptors")
        .with_callback(|o| {
            if let Ok(fds) = fs::read_dir("/proc/self/fd") {
                o.observe(fds.count() as u64, &[]);
            }
        })
        .build();

    meter
        .u64_observable_gauge("bobbin_jemalloc")
        .with_unit("By")
        .with_description("jemalloc memory by kind")
        .with_callback(|o| {
            // jemalloc stats are cached until the epoch is advanced
            if epoch::advance().is_err() {
                return;
            }
            for (kind, bytes) in [
                ("allocated", stats::allocated::read()),
                ("active", stats::active::read()),
                ("resident", stats::resident::read()),
                ("retained", stats::retained::read()),
                ("mapped", stats::mapped::read()),
            ] {
                if let Ok(bytes) = bytes {
                    o.observe(bytes as u64, &[KeyValue::new("kind", kind)]);
                }
            }
        })
        .build();
    meter
        .u64_observable_gauge("bobbin_memory")
        .with_unit("By")
        .with_description("cgroup memory in use, next to the budget bobbin sized itself to")
        .with_callback(move |o| {
            if let Some(current) = mem::read_current() {
                o.observe(current.bytes(), &[KeyValue::new("kind", "current")]);
            }
            if let Some(budget) = budget {
                o.observe(budget.bytes(), &[KeyValue::new("kind", "budget")]);
            }
        })
        .build();
}

fn cpu_seconds() -> Option<f64> {
    let ticks = cpu_ticks(&fs::read_to_string("/proc/self/stat").ok()?)?;
    Some(ticks as f64 / TICKS_PER_SECOND)
}

fn status_field(name: &str) -> Option<u64> {
    status_value(&fs::read_to_string("/proc/self/status").ok()?, name)
}

// comm can contain spaces and parentheses, so split past the last ')' to find `utime` and `stime`
fn cpu_ticks(stat: &str) -> Option<u64> {
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let user: u64 = fields.next()?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some(user + system)
}

fn status_value(status: &str, name: &str) -> Option<u64> {
    let line = status.lines().find(|line| line.starts_with(name))?;
    line[name.len()..].split_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_ticks_sum_utime_and_stime_past_a_spaced_command() {
        let stat =
            "4242 (tokio worker 1) S 1 4242 4242 0 -1 4194560 812 0 0 0 150 25 0 0 20 0 9 0 12345";
        assert_eq!(cpu_ticks(stat), Some(175));
    }

    #[test]
    fn status_values_are_read_by_field_name() {
        let status = "Name:\tbobbin\nVmRSS:\t  20480 kB\nThreads:\t9\n";
        assert_eq!(status_value(status, "VmRSS:"), Some(20480));
        assert_eq!(status_value(status, "Threads:"), Some(9));
        assert_eq!(status_value(status, "VmSwap:"), None);
    }
}
