use crate::grant::grant_cob;

grant_cob! {
    change = BlocklistChange,
    ops = { Add(Grant), Remove(Removal) },
    cob = BlocklistCob,
    state = Blocklist,
    type_name = "sh.tangled.knot.block",
}
