knot_types::read_counter!(
    CobReads,
    record_read,
    cob_reads,
    reset_cob_reads,
    add_cob_reads,
    measure
);

pub mod append_recoveries {
    knot_types::read_counter!(Recoveries, record, count_recoveries, reset, add, measure);
}
