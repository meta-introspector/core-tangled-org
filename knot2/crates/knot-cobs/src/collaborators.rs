use crate::grant::roll_cob;

roll_cob! {
    change = CollaboratorsChange,
    ops = { Add(Grant), Invite(Invite), Accept(Accept), Remove(Removal) },
    cob = CollaboratorsCob,
    state = Collaborators,
    type_name = "sh.tangled.repo.collaborator",
}
