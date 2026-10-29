package models

import (
	"slices"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/idresolver"
)

func TestStateTypesFollowLegacyPreferences(t *testing.T) {
	prefs := DefaultNotificationPreferences("did:plc:me")
	prefs.IssueClosed = false
	prefs.PullMerged = false

	for typ, want := range map[NotificationType]bool{
		NotificationTypeIssueClosed: false,
		NotificationTypePullMerged:  false,
		NotificationTypePullClosed:  false,
		NotificationTypeIssueReopen: true,
		NotificationTypePullReopen:  true,
	} {
		if got := prefs.ShouldNotify(typ); got != want {
			t.Errorf("ShouldNotify(%s) = %v, want %v", typ, got, want)
		}
	}

	prefs.IssueCreated = false
	prefs.PullCreated = false
	if prefs.ShouldNotify(NotificationTypeIssueReopen) || prefs.ShouldNotify(NotificationTypePullReopen) {
		t.Error("reopen types ride on the created prefs")
	}
}

func TestStateTypesAreWorkEmailAndHaveIcons(t *testing.T) {
	for _, typ := range []NotificationType{
		NotificationTypeIssueClosed, NotificationTypeIssueReopen,
		NotificationTypePullMerged, NotificationTypePullClosed, NotificationTypePullReopen,
	} {
		if Category(typ) != "work" {
			t.Errorf("%s category = %q, want work", typ, Category(typ))
		}
		if (&Notification{Type: typ}).Icon() == "" {
			t.Errorf("%s has no icon", typ)
		}
		inWork := slices.Contains(WorkNotificationTypes, typ)
		inEmail := slices.Contains(EmailNotificationTypes, typ)
		if !inWork || !inEmail {
			t.Errorf("%s work=%v email=%v, want both", typ, inWork, inEmail)
		}
	}
}

func TestRepoIsNamedByItsOwnersHandle(t *testing.T) {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: syntax.DID("did:plc:owner"), Handle: syntax.Handle("tangled.org")})
	res := idresolver.NewMockResolver(dir)

	n := &Notification{
		Type:       NotificationTypeIssueCreated,
		RepoDid:    "did:plc:repo",
		RepoOwner:  "did:plc:owner",
		RepoName:   "core",
		EntityAt:   "749",
		EntityKind: EntityKindIssue,
	}
	if got := n.RepoOwnerHandle(res); got != "tangled.org" {
		t.Errorf("RepoOwnerHandle = %q, want tangled.org", got)
	}
	if got := n.URL(res); got != "/tangled.org/core/issues/749" {
		t.Errorf("URL = %q, want /tangled.org/core/issues/749", got)
	}
}
