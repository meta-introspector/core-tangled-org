package db

import "slices"

func MarkPrivate(e Execer, repoDid string) error {
	_, err := e.Exec(`insert or ignore into private_spaces (repo_did) values (?)`, repoDid)
	return err
}

func IsPrivate(e Execer, repoDid string) (bool, error) {
	var private bool
	err := e.QueryRow(`select exists (select 1 from private_spaces where repo_did = ?)`, repoDid).Scan(&private)
	return private, err
}

// the owner and the collaborators, as far as the synced records say
func ListMembers(e Execer, repoDid string) ([]string, error) {
	return queryStrings(e,
		`select owner_did from repo_names where repo_did = ? and owner_did != ''
		 union select did from repo_collaborators where repo_did = ?`,
		repoDid, repoDid,
	)
}

// a public repo keeps notices for people who stopped being its collaborators,
// so only a private one is pruned
func PruneNonMembers(e Execer, repoDid string) error {
	_, err := e.Exec(
		`delete from notifications
		 where repo_did = ?1 and exists (select 1 from private_spaces where repo_did = ?1)
		   and recipient_did not in (
			select owner_did from repo_names where repo_did = ?1
			union select did from repo_collaborators where repo_did = ?1)`,
		repoDid,
	)
	return err
}

// only a private repo's members may hear of it
func MayNotify(e Execer, repoDid, did string) (bool, error) {
	private, err := IsPrivate(e, repoDid)
	if err != nil {
		return false, err
	}
	if !private {
		return true, nil
	}
	members, err := ListMembers(e, repoDid)
	return slices.Contains(members, did), err
}
