use bobbin_runtime::MemoryBudget;

const MEMORY_MAX_PATH: &str = "/sys/fs/cgroup/memory.max";
const MEMORY_HIGH_PATH: &str = "/sys/fs/cgroup/memory.high";
const MEMORY_CURRENT_PATH: &str = "/sys/fs/cgroup/memory.current";
// cgroup v1 fallback, which is what cloud run's gen2 sandbox mounts
const V1_LIMIT_PATH: &str = "/sys/fs/cgroup/memory/memory.limit_in_bytes";
const V1_USAGE_PATH: &str = "/sys/fs/cgroup/memory/memory.usage_in_bytes";
// v1 reports no limit as `PAGE_COUNTER_MAX` pages in bytes, just under 2^63
// https://github.com/torvalds/linux/blob/v6.12/include/linux/page_counter.h#L44-L48
const V1_UNLIMITED_FROM: u64 = 1 << 62;
const HIGH_WATERMARK_NUMERATOR: u64 = 8;
const HIGH_WATERMARK_DENOMINATOR: u64 = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BudgetSource {
    CgroupV2,
    CgroupV1,
    Unconstrained,
    NoCgroup,
    MalformedLimit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ParsedMax {
    Unlimited,
    Bytes(MemoryBudget),
    Malformed,
}

pub fn detect_budget() -> (Option<MemoryBudget>, BudgetSource) {
    if let Ok(raw) = std::fs::read_to_string(MEMORY_MAX_PATH) {
        return budget_from(parse_memory_max(&raw), BudgetSource::CgroupV2);
    }
    if let Ok(raw) = std::fs::read_to_string(V1_LIMIT_PATH) {
        return budget_from(parse_v1_limit(&raw), BudgetSource::CgroupV1);
    }
    (None, BudgetSource::NoCgroup)
}

fn budget_from(parsed: ParsedMax, source: BudgetSource) -> (Option<MemoryBudget>, BudgetSource) {
    match parsed {
        ParsedMax::Bytes(budget) => (Some(budget), source),
        ParsedMax::Unlimited => (None, BudgetSource::Unconstrained),
        ParsedMax::Malformed => (None, BudgetSource::MalformedLimit),
    }
}

fn parse_memory_max(raw: &str) -> ParsedMax {
    match raw.trim() {
        "max" => ParsedMax::Unlimited,
        bytes => bytes
            .parse::<u64>()
            .map(|n| ParsedMax::Bytes(MemoryBudget::new(n)))
            .unwrap_or(ParsedMax::Malformed),
    }
}

fn parse_v1_limit(raw: &str) -> ParsedMax {
    match raw.trim().parse::<u64>() {
        Ok(bytes) if bytes >= V1_UNLIMITED_FROM => ParsedMax::Unlimited,
        Ok(bytes) => ParsedMax::Bytes(MemoryBudget::new(bytes)),
        Err(_) => ParsedMax::Malformed,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HighWatermark(u64);

impl HighWatermark {
    pub fn from_budget(budget: MemoryBudget) -> Self {
        Self(budget.bytes() / HIGH_WATERMARK_DENOMINATOR * HIGH_WATERMARK_NUMERATOR)
    }

    pub const fn bytes(self) -> u64 {
        self.0
    }
}

pub fn try_set_high(budget: MemoryBudget) {
    let high = HighWatermark::from_budget(budget);
    if !std::path::Path::new(MEMORY_HIGH_PATH).exists() {
        tracing::info!(
            high_bytes = high.bytes(),
            "no memory.high on cgroup v1, skipping"
        );
        return;
    }
    match std::fs::write(MEMORY_HIGH_PATH, high.bytes().to_string()) {
        Ok(()) => tracing::info!(
            high_bytes = high.bytes(),
            "set memory.high throttle watermark"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            high_bytes = high.bytes(),
            "could not self-write memory.high, set it via compose or ops"
        ),
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct MemoryCurrent(u64);

impl MemoryCurrent {
    pub const fn bytes(self) -> u64 {
        self.0
    }
}

// `usage_in_bytes` counts page cache like `memory.current`, so watcher ratios hold on v1
pub fn read_current() -> Option<MemoryCurrent> {
    [MEMORY_CURRENT_PATH, V1_USAGE_PATH]
        .into_iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(MemoryCurrent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_max_reads_as_no_budget() {
        assert_eq!(parse_memory_max("max\n"), ParsedMax::Unlimited);
    }

    #[test]
    fn numeric_limit_reads_as_budget() {
        assert_eq!(
            parse_memory_max("104857600\n"),
            ParsedMax::Bytes(MemoryBudget::new(104_857_600)),
        );
    }

    #[test]
    fn garbage_reads_as_malformed() {
        assert_eq!(parse_memory_max("not-a-number"), ParsedMax::Malformed);
    }

    #[test]
    fn v1_page_counter_max_reads_as_no_budget() {
        assert_eq!(
            parse_v1_limit("9223372036854771712\n"),
            ParsedMax::Unlimited
        );
    }

    #[test]
    fn v1_limit_reads_as_budget() {
        assert_eq!(
            parse_v1_limit("2147483648\n"),
            ParsedMax::Bytes(MemoryBudget::new(2_147_483_648)),
        );
    }

    #[test]
    fn v1_garbage_reads_as_malformed() {
        assert_eq!(parse_v1_limit("-1"), ParsedMax::Malformed);
    }

    #[test]
    fn budget_keeps_the_hierarchy_it_came_from() {
        let budget = MemoryBudget::new(2_147_483_648);
        assert_eq!(
            budget_from(ParsedMax::Bytes(budget), BudgetSource::CgroupV1),
            (Some(budget), BudgetSource::CgroupV1),
        );
        assert_eq!(
            budget_from(ParsedMax::Unlimited, BudgetSource::CgroupV1),
            (None, BudgetSource::Unconstrained),
        );
    }

    #[test]
    fn high_watermark_is_eighty_percent_of_budget() {
        let high = HighWatermark::from_budget(MemoryBudget::new(100 * 1024 * 1024));
        assert_eq!(high.bytes(), 80 * 1024 * 1024);
    }
}
