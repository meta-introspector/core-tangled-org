package db

import (
	"database/sql"
	"errors"
	"strings"
)

// tids sort as strings, so > is enough
func RevIsNew(e Execer, uri, rev string) bool {
	var stored string
	_ = e.QueryRow(`select rev from record_revs where uri = ?`, uri).Scan(&stored)
	return rev > stored
}

func PutRev(e Execer, uri, rev string) error {
	_, err := e.Exec(
		`insert into record_revs (uri, rev) values (?, ?)
		 on conflict(uri) do update set rev = excluded.rev`,
		uri, rev,
	)
	return err
}

// the rev is written with its notices, so having one means they landed
// sql.ErrNoRows means the record was never ingested
func GetIngested(e Execer, uri string) (rev, cid string, err error) {
	if err := e.QueryRow(`select rev from record_revs where uri = ?`, uri).Scan(&rev); err != nil {
		return "", "", err
	}
	// no entity row just means the record has no cid
	if err := e.QueryRow(`select cid from entity_titles where at_uri = ?`, uri).Scan(&cid); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return "", "", err
	}
	return rev, cid, nil
}

func PutCollaborator(e Execer, repoDid, did string) error {
	_, err := e.Exec(`insert or ignore into repo_collaborators (repo_did, did) values (?, ?)`, repoDid, did)
	return err
}

func DeleteCollaborator(e Execer, repoDid, did string) error {
	_, err := e.Exec(`delete from repo_collaborators where repo_did = ? and did = ?`, repoDid, did)
	return err
}

func ListCollaborators(e Execer, repoDid string) ([]string, error) {
	return queryStrings(e, `select did from repo_collaborators where repo_did = ?`, repoDid)
}

type Comment struct {
	Uri       string
	TicketUri string
	ReplyTo   string
	Author    string
}

func PutComment(e Execer, c Comment) error {
	root := c.Uri
	if c.ReplyTo != "" {
		root = c.ReplyTo
		var parentRoot string
		if err := e.QueryRow(`select root from comments where uri = ?`, c.ReplyTo).Scan(&parentRoot); err == nil {
			root = parentRoot
		}
	}
	_, err := e.Exec(
		`insert into comments (uri, ticket_uri, root, author_did) values (?, ?, ?, ?)
		 on conflict(uri) do nothing`,
		c.Uri, c.TicketUri, root, c.Author,
	)
	return err
}

func DeleteComment(e Execer, uri string) error {
	_, err := e.Exec(`delete from comments where uri = ?`, uri)
	return err
}

// the parent may be the root itself, which has no comments row
func ThreadParticipants(e Execer, parentUri string) ([]string, error) {
	return queryStrings(e,
		`select distinct author_did from comments
		 where root = coalesce((select root from comments where uri = ?), ?)`,
		parentUri, parentUri,
	)
}

func TicketParticipants(e Execer, ticketUri string) ([]string, error) {
	return queryStrings(e,
		`select distinct author_did from comments
		 where ticket_uri = ? or ticket_uri in (select uri from patches where ticket_uri = ?)
		 union select author_did from entity_titles where at_uri = ? and author_did != ''`,
		ticketUri, ticketUri, ticketUri,
	)
}

func PutPatch(e Execer, uri, ticketUri string) error {
	_, err := e.Exec(
		`insert into patches (uri, ticket_uri) values (?, ?)
		 on conflict(uri) do update set ticket_uri = excluded.ticket_uri`,
		uri, ticketUri,
	)
	return err
}

func DeletePatch(e Execer, uri string) error {
	_, err := e.Exec(`delete from patches where uri = ?`, uri)
	return err
}

func GetPatchTicket(e Execer, uri string) string {
	var ticketUri string
	_ = e.QueryRow(`select ticket_uri from patches where uri = ?`, uri).Scan(&ticketUri)
	return ticketUri
}

func PutSubscription(e Execer, author, rkey, subject string, ignore bool) error {
	_, err := e.Exec(
		`insert into subscriptions (author_did, rkey, subject, ignore) values (?, ?, ?, ?)
		 on conflict(author_did, rkey) do update set subject = excluded.subject, ignore = excluded.ignore`,
		author, rkey, subject, ignore,
	)
	return err
}

func DeleteSubscription(e Execer, author, rkey string) error {
	_, err := e.Exec(`delete from subscriptions where author_did = ? and rkey = ?`, author, rkey)
	return err
}

// max rkey is the newest since tids sort by time
func ListSubscribers(e Execer, subjects ...string) (subscribers, ignorers []string, err error) {
	ph := strings.TrimSuffix(strings.Repeat("?, ", len(subjects)), ", ")
	args := make([]any, len(subjects))
	for i, s := range subjects {
		args[i] = s
	}
	rows, err := e.Query(`
		select author_did, ignore from subscriptions s
		where subject in (`+ph+`)
		  and rkey = (select max(rkey) from subscriptions where author_did = s.author_did and subject = s.subject)`,
		args...,
	)
	if err != nil {
		return nil, nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var did string
		var ignore bool
		if err := rows.Scan(&did, &ignore); err != nil {
			return nil, nil, err
		}
		if ignore {
			ignorers = append(ignorers, did)
		} else {
			subscribers = append(subscribers, did)
		}
	}
	return subscribers, ignorers, rows.Err()
}

func queryStrings(e Execer, query string, args ...any) ([]string, error) {
	rows, err := e.Query(query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var s string
		if err := rows.Scan(&s); err != nil {
			return nil, err
		}
		out = append(out, s)
	}
	return out, rows.Err()
}
