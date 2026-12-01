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

func GetWatermark(e Execer, repoDid string) (string, error) {
	var mark sql.NullString
	err := e.QueryRow(`select watermark from private_spaces where repo_did = ?`, repoDid).Scan(&mark)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return mark.String, err
}

// a sync still in flight can commit after MarkPublished, so a published row keeps its watermark
func SaveWatermark(e Execer, repoDid, rev string) error {
	_, err := e.Exec(
		`insert into private_spaces (repo_did, watermark) values (?, ?)
		 on conflict(repo_did) do update set watermark = excluded.watermark where published = 0`,
		repoDid, rev,
	)
	return err
}

const matchingClaim = `r.owner_did != '' and p.claimed_owner = r.owner_did and p.claimed_slug = lower(r.name)`

func IsClaimed(e Execer, repoDid string) (bool, error) {
	var claimed bool
	err := e.QueryRow(
		`select exists (
			select 1 from private_spaces p join repo_names r on r.repo_did = p.repo_did
			where p.repo_did = ? and `+matchingClaim+`)`,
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

func DropClaimsBy(e Execer, owner string) error {
	_, err := e.Exec(
		`update private_spaces set claimed_owner = '', claimed_slug = '', claim_retry_at = 0 where claimed_owner = ?`,
		owner,
	)
	return err
}

func DeferClaim(e Execer, repoDid string, until time.Time) error {
	_, err := e.Exec(`update private_spaces set claim_retry_at = ? where repo_did = ?`, until.Unix(), repoDid)
	return err
}

func ListClaimsDue(e Execer, now time.Time) ([]string, error) {
	return queryStrings(e,
		`select p.repo_did from private_spaces p join repo_names r on r.repo_did = p.repo_did
		 where p.watermark is not null and r.owner_did != '' and p.claim_retry_at <= ?
		   and (p.claimed_owner != r.owner_did or p.claimed_slug != lower(r.name))`,
		now.Unix(),
	)
}

type PrivateRepo struct {
	Did  string
	Held bool
}

func ListPrivate(e Execer) ([]PrivateRepo, error) {
	rows, err := e.Query(`select repo_did, watermark is not null from private_spaces where published = 0`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var repos []PrivateRepo
	for rows.Next() {
		var repo PrivateRepo
		if err := rows.Scan(&repo.Did, &repo.Held); err != nil {
			return nil, err
		}
		repos = append(repos, repo)
	}
	return repos, rows.Err()
}

// keep the row because deleting it lets a queued sync re-insert it as private
func MarkPublished(e Execer, repoDid string) error {
	_, err := e.Exec(
		`update private_spaces set published = 1, watermark = null, claimed_owner = '', claimed_slug = '', claim_retry_at = 0
		 where repo_did = ?`,
		repoDid,
	)
	return err
}

func IsPrivate(e Execer, repoDid string) (bool, error) {
	var private bool
	err := e.QueryRow(`select exists (select 1 from private_spaces where repo_did = ? and published = 0)`, repoDid).Scan(&private)
	return private, err
}

func IsPublished(e Execer, repoDid string) (bool, error) {
	var published bool
	err := e.QueryRow(`select exists (select 1 from private_spaces where repo_did = ? and published = 1)`, repoDid).Scan(&published)
	return published, err
}

func ListMembers(e Execer, repoDid string) ([]string, error) {
	return queryStrings(e,
		`select owner_did from repo_names where repo_did = ? and owner_did != ''
		 union select did from repo_collaborators where repo_did = ?`,
		repoDid, repoDid,
	)
}

// ascii "0" is one past "/" to bound the at-uri prefix
func recordRange(repoDid string) (from, to string) {
	return "at://" + repoDid + "/", "at://" + repoDid + "0"
}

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
	_, err := e.Exec(
		`update private_spaces set watermark = null, claimed_owner = '', claimed_slug = '', claim_retry_at = 0 where repo_did = ?`,
		repoDid,
	)
	return err
}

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

func PruneNonMembers(e Execer, repoDid string) error {
	_, err := e.Exec(
		`delete from notifications
		 where repo_did = ?1 and exists (select 1 from private_spaces where repo_did = ?1 and published = 0)
		   and recipient_did not in (
			select owner_did from repo_names where repo_did = ?1
			union select did from repo_collaborators where repo_did = ?1)`,
		repoDid,
	)
	return err
}

func ForgetRecords(e Execer, uris []string) error {
	for _, uri := range uris {
		for _, query := range []string{
			`delete from entity_titles where at_uri = ?`,
			`delete from comments where uri = ?`,
			`delete from patches where uri = ?`,
			`delete from record_revs where uri = ?`,
		} {
			if _, err := e.Exec(query, uri); err != nil {
				return err
			}
		}
	}
	return nil
}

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
