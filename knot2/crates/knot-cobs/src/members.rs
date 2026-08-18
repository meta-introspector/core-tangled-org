use crate::grant::roster_cob;

roster_cob! {
    change = MembersChange,
    ops = { Add(Grant), Invite(Invite), Accept(Accept), Remove(Removal) },
    cob = MembersCob,
    state = Members,
    type_name = "sh.tangled.knot.member",
}
