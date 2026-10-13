use crate::grant::grant_cob;

grant_cob! {
    change = CollaboratorsChange,
    ops = { Add(Grant), Invite(Invite), Accept(Accept), Remove(Removal) },
    cob = CollaboratorsCob,
    state = Collaborators,
    type_name = "org.tangled.graph.collaborator",
}
