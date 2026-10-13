use crate::grant::grant_cob;

grant_cob! {
    change = MembersChange,
    ops = { Add(Grant), Invite(Invite), Accept(Accept), Remove(Removal) },
    cob = MembersCob,
    state = Members,
    type_name = "org.tangled.knot.member",
}
