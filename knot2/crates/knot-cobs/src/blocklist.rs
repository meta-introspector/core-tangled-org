use crate::grant::roster_cob;

roster_cob! {
    change = BlocklistChange,
    ops = { Add(Grant), Remove(Removal) },
    cob = BlocklistCob,
    state = Blocklist,
    type_name = "sh.tangled.knot.block",
}
