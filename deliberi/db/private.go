package db

import (
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"tangled.org/core/sets"
)

func MarkPrivate(e Execer, repoDid string) error {
	_, err := e.Exec(`insert or ignore into private_spaces (repo_did) values (?)`, repoDid)
	return err
}

// the rev of the newest op applied, "" when the repo isn't held
func GetWatermark(e Execer, repoDid string) (string, error) {
	var mark sql.NullString
	err := e.QueryRow(`select watermark from private_spaces where repo_did = ?`, repoDid).Scan(&mark)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return mark.String, err
}

func SaveWatermark(e Execer, repoDid, rev string) error {
	_, err := e.Exec(
		`insert into private_spaces (repo_did, watermark) values (?, ?)
		 on conflict(repo_did) do update set watermark = excluded.watermark`,
		repoDid, rev,
	)
	return err
}

// a repo is claimed while its manifest still names the owner and slug whose declaration was found.
// the slug is lowercased by sqlite too, which only knows ascii: any other name stays unclaimed
func IsClaimed(e Execer, repoDid string) (bool, error) {
	var claimed bool
	err := e.QueryRow(
		`select exists (
			select 1 from private_spaces p join repo_names r on r.repo_did = p.repo_did
			where p.repo_did = ? and r.owner_did != ''
			  and p.claimed_owner = r.owner_did and p.claimed_slug = lower(r.name))`,
		repoDid,
	).Scan(&claimed)
	return claimed, err
}

func SaveClaim(e Execer, repoDid, owner, slug string) error {
	_, err := e.Exec(
		`update private_spaces set claimed_owner = ?, claimed_slug = ?, claim_retry_at = 0 where repo_did = ?`,
		owner, slug, repoDid,
	)
	return err
}

func DeferClaim(e Execer, repoDid string, until time.Time) error {
	_, err := e.Exec(`update private_spaces set claim_retry_at = ? where repo_did = ?`, until.Unix(), repoDid)
	return err
}

// held repos whose manifest names someone other than who was found to own them, and that are due a look
func ListClaimsDue(e Execer, now time.Time) ([]string, error) {
	return queryStrings(e,
		`select p.repo_did from private_spaces p join repo_names r on r.repo_did = p.repo_did
		 where p.watermark is not null and r.owner_did != '' and p.claim_retry_at <= ?
		   and (p.claimed_owner != r.owner_did or p.claimed_slug != lower(r.name))`,
		now.Unix(),
	)
}

// the private repos whose copy is held
func ListHeld(e Execer) ([]string, error) {
	return queryStrings(e, `select repo_did from private_spaces where watermark is not null`)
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

// "0" sorts right after "/", so a key between these is a record of the repo
func recordRange(repoDid string) (from, to string) {
	return "at://" + repoDid + "/", "at://" + repoDid + "0"
}

// forgets what was synced from a private repo, but keeps who was told what:
// the members still see their notifications when the mirror holds the repo again
func LapsePrivateRepo(e Execer, repoDid string) error {
	from, to := recordRange(repoDid)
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
	// not held any more, so the next sync starts from a bootstrap
	_, err := e.Exec(
		`update private_spaces set watermark = null, claimed_owner = '', claimed_slug = '', claim_retry_at = 0 where repo_did = ?`,
		repoDid,
	)
	return err
}

// a deleted repo is gone, notifications and subscriptions to it included
func WipePrivateRepo(e Execer, repoDid string) error {
	if err := LapsePrivateRepo(e, repoDid); err != nil {
		return err
	}
	for _, query := range []string{
		`delete from notifications where repo_did = ?`,
		`delete from private_spaces where repo_did = ?`,
	} {
		if _, err := e.Exec(query, repoDid); err != nil {
			return err
		}
	}
	from, to := recordRange(repoDid)
	_, err := e.Exec(`delete from subscriptions where subject = ? or (subject >= ? and subject < ?)`, repoDid, from, to)
	return err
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

// the rows of a private repo about a record the mirror no longer lists. listed holds every uri
// of the repo it does list, so it has to be complete
func PruneGone(e Execer, repoDid string, listed sets.Set[string]) error {
	prefix := "at://" + repoDid + "/"
	rows, err := e.Query(`select id, at_uri, entity_at from notifications where repo_did = ?`, repoDid)
	if err != nil {
		return err
	}
	var gone []int64
	for rows.Next() {
		var id int64
		var atUri, entityAt string
		if err := rows.Scan(&id, &atUri, &entityAt); err != nil {
			rows.Close()
			return err
		}
		// state changes are keyed "<ticket>#<rev>"
		record, _, _ := strings.Cut(atUri, "#")
		for _, uri := range []string{record, entityAt} {
			if strings.HasPrefix(uri, prefix) && !listed.Contains(uri) {
				gone = append(gone, id)
				break
			}
		}
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return err
	}
	for _, id := range gone {
		if _, err := e.Exec(`delete from notifications where id = ?`, id); err != nil {
			return err
		}
	}
	return nil
}

// only a private repo's members may hear of it, and only once its owner has claimed it
func MayNotify(e Execer, repoDid, did string) (bool, error) {
	private, err := IsPrivate(e, repoDid)
	if err != nil {
		return false, err
	}
	if !private {
		return true, nil
	}
	claimed, err := IsClaimed(e, repoDid)
	if err != nil || !claimed {
		return false, err
	}
	members, err := ListMembers(e, repoDid)
	return slices.Contains(members, did), err
}
