package db

import (
	"fmt"
	"slices"
)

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

// forgets what was synced from a private repo, but keeps who was told what:
// the members still see their notifications when the mirror holds the repo again
func LapsePrivateRepo(e Execer, repoDid string) error {
	// "0" sorts right after "/", so this range on the key is exactly the repo's records
	from, to := "at://"+repoDid+"/", "at://"+repoDid+"0"
	for _, key := range [][2]string{
		{"entity_titles", "at_uri"},
		{"comments", "uri"},
		{"patches", "uri"},
		{"record_revs", "uri"},
	} {
		if _, err := e.Exec(fmt.Sprintf(`delete from %s where %s >= ? and %s < ?`, key[0], key[1], key[1]), from, to); err != nil {
			return err
		}
	}
	for _, table := range []string{"repo_collaborators", "repo_names"} {
		if _, err := e.Exec(`delete from `+table+` where repo_did = ?`, repoDid); err != nil {
			return err
		}
	}
	return nil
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
