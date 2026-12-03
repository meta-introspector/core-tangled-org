package db

import (
	"context"
	"fmt"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

type RepoCollaborator struct {
	OwnerDid syntax.DID
	Rkey     syntax.RecordKey
	Subject  syntax.DID
	RepoDid  syntax.DID
}

func (d *DB) AddRepoCollaborator(c RepoCollaborator) error {
	_, err := d.Exec(
		`insert into repo_collaborators (owner_did, rkey, subject, repo_did)
		 values (?, ?, ?, ?)
		 on conflict(owner_did, rkey) do update set
		     subject  = excluded.subject,
		     repo_did = excluded.repo_did`,
		c.OwnerDid.String(), c.Rkey.String(), c.Subject.String(), c.RepoDid.String(),
	)
	return err
}

func (d *DB) AddKnotCollaborator(repoDid, subject syntax.DID) error {
	_, err := d.Exec(
		`insert into repo_collaborators (owner_did, rkey, subject, repo_did)
		 values (?, ?, ?, ?)
		 on conflict(owner_did, rkey) do nothing`,
		repoDid.String(), subject.String(), subject.String(), repoDid.String(),
	)
	return err
}

func scanCollab(row interface{ Scan(...any) error }) (*RepoCollaborator, error) {
	var owner, rkey, subject, repoDid string
	if err := row.Scan(&owner, &rkey, &subject, &repoDid); err != nil {
		return nil, err
	}
	return &RepoCollaborator{
		OwnerDid: syntax.DID(owner),
		Rkey:     syntax.RecordKey(rkey),
		Subject:  syntax.DID(subject),
		RepoDid:  syntax.DID(repoDid),
	}, nil
}

func (d *DB) DeleteRepoCollaboratorBySubjectRepo(subject, repoDid syntax.DID) error {
	_, err := d.Exec(
		`delete from repo_collaborators where repo_did = ? and subject = ?`,
		repoDid.String(), subject.String(),
	)
	if err != nil {
		return fmt.Errorf("delete collaborator %s on %s: %w", subject, repoDid, err)
	}
	return nil
}

func (d *DB) DeleteRepoCollaboratorsByRepoDid(repoDid syntax.DID) error {
	_, err := d.Exec(`delete from repo_collaborators where repo_did = ?`, repoDid.String())
	if err != nil {
		return fmt.Errorf("delete collaborators for %s: %w", repoDid, err)
	}
	return nil
}

func (d *DB) ListCollaboratorsByRepoDid(repoDid syntax.DID) ([]RepoCollaborator, error) {
	return d.listCollaborators(
		`select owner_did, rkey, subject, repo_did from repo_collaborators where repo_did = ?`,
		fmt.Sprintf("list collaborators for %s", repoDid),
		repoDid.String(),
	)
}

func (d *DB) ListKnotCollaboratorsByRepoDid(repoDid syntax.DID) ([]RepoCollaborator, error) {
	return d.listCollaborators(
		`select owner_did, rkey, subject, repo_did from repo_collaborators
		 where repo_did = ? and owner_did = ?`,
		fmt.Sprintf("list knot collaborators for %s", repoDid),
		repoDid.String(), repoDid.String(),
	)
}

func (d *DB) listCollaborators(query, queryError string, args ...any) ([]RepoCollaborator, error) {
	rows, err := d.Query(query, args...)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", queryError, err)
	}
	defer rows.Close()

	var out []RepoCollaborator
	for rows.Next() {
		c, err := scanCollab(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, *c)
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	return out, nil
}

func (d *DB) IsProjectedCollaborator(ctx context.Context, repo, actor syntax.DID) (bool, error) {
	var allowed bool
	err := d.QueryRowContext(ctx, `select exists(select 1 from repo_collaborators
    where owner_did = ?1 and repo_did = ?1 and rkey = ?2 and subject = ?2)`, repo, actor).Scan(&allowed)
	return allowed, err
}
