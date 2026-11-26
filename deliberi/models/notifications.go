package models

import (
	"context"
	"fmt"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/idresolver"
)

type NotificationType string

const (
	NotificationTypeRepoStarred         NotificationType = "repo_starred"
	NotificationTypeIssueCreated        NotificationType = "issue_created"
	NotificationTypeIssueCommented      NotificationType = "issue_commented"
	NotificationTypePullCreated         NotificationType = "pull_created"
	NotificationTypePullCommented       NotificationType = "pull_commented"
	NotificationTypeFollowed            NotificationType = "followed"
	NotificationTypeUserMentioned       NotificationType = "user_mentioned"
	NotificationTypeCollaboratorInvited NotificationType = "collaborator_invited"
	NotificationTypeOrgMemberInvited    NotificationType = "org_member_invited"
	NotificationTypeIssueClosed         NotificationType = "issue_closed"
	NotificationTypeIssueReopen         NotificationType = "issue_reopen"
	NotificationTypePullMerged          NotificationType = "pull_merged"
	NotificationTypePullClosed          NotificationType = "pull_closed"
	NotificationTypePullReopen          NotificationType = "pull_reopen"
)

// issues and pulls share one record type (org.tangled.track.ticket), so the
// kind is persisted rather than read off the entity's collection
type EntityKind string

const (
	EntityKindIssue EntityKind = "issue"
	EntityKindPull  EntityKind = "pull"
)

var SocialNotificationTypes = []NotificationType{
	NotificationTypeRepoStarred,
	NotificationTypeFollowed,
}

var WorkNotificationTypes = []NotificationType{
	NotificationTypeIssueCreated,
	NotificationTypeIssueCommented,
	NotificationTypePullCreated,
	NotificationTypePullCommented,
	NotificationTypeUserMentioned,
	NotificationTypeCollaboratorInvited,
	NotificationTypeOrgMemberInvited,
	NotificationTypeIssueClosed,
	NotificationTypeIssueReopen,
	NotificationTypePullMerged,
	NotificationTypePullClosed,
	NotificationTypePullReopen,
}

// email digest types; social types (repo_starred, followed) are excluded.
var EmailNotificationTypes = []NotificationType{
	NotificationTypeIssueCreated,
	NotificationTypeIssueCommented,
	NotificationTypePullCreated,
	NotificationTypePullCommented,
	NotificationTypeUserMentioned,
	NotificationTypeIssueClosed,
	NotificationTypeIssueReopen,
	NotificationTypePullMerged,
	NotificationTypePullClosed,
	NotificationTypePullReopen,
}

type Notification struct {
	ID           int64
	RecipientDid string
	AtUri        string // source record (comment/ticket/star/follow), or ticket#rev for state changes; dedupe key
	Type         NotificationType
	ActorDid     string
	RepoDid      string
	KnotDid      string
	RepoName     string // not stored; filled from the repo cache when the digest reads
	RepoOwner    string // not stored; filled from the repo cache when the digest reads
	EntityAt     string // related ticket at-uri (for links); source itself for tickets
	EntityKind   EntityKind
	EntityTitle  string
	Body         string // markdown of the ticket or comment that caused it, empty for state changes and social
	Read         bool
	Emailed      bool
	Created      time.Time
}

func (n *Notification) Icon() string {
	switch n.Type {
	case NotificationTypeRepoStarred:
		return "star"
	case NotificationTypeIssueCreated, NotificationTypeIssueReopen:
		return "circle-dot"
	case NotificationTypeIssueClosed:
		return "ban"
	case NotificationTypePullMerged:
		return "git-merge"
	case NotificationTypePullClosed:
		return "git-pull-request-closed"
	case NotificationTypeIssueCommented, NotificationTypePullCommented:
		return "message-square"
	case NotificationTypePullCreated, NotificationTypePullReopen:
		return "git-pull-request-create"
	case NotificationTypeFollowed:
		return "user-plus"
	case NotificationTypeUserMentioned:
		return "at-sign"
	case NotificationTypeCollaboratorInvited:
		return "users-round"
	default:
		return ""
	}
}

func resolveHandle(res *idresolver.Resolver, did string) string {
	if id, err := res.ResolveIdent(context.Background(), did); err == nil && !id.Handle.IsInvalidHandle() {
		return id.Handle.String()
	}
	return did
}

// a repo did has no handle of its own, so a repo is named by its owner
func (n *Notification) RepoOwnerHandle(res *idresolver.Resolver) string {
	if n.RepoOwner == "" {
		return n.RepoDid
	}
	return resolveHandle(res, n.RepoOwner)
}

func (n *Notification) URL(res *idresolver.Resolver) string {
	switch n.Type {
	case NotificationTypeFollowed:
		return "/" + resolveHandle(res, n.ActorDid)
	}
	if n.RepoDid == "" || n.RepoName == "" {
		return ""
	}
	repoHandle := n.RepoOwnerHandle(res)
	slug := strings.ToLower(n.RepoName)
	switch {
	case n.EntityAt == "":
	case n.EntityKind == EntityKindIssue:
		return fmt.Sprintf("/%s/%s/issues/%s", repoHandle, slug, entityID(n.EntityAt))
	case n.EntityKind == EntityKindPull:
		return fmt.Sprintf("/%s/%s/pulls/%s", repoHandle, slug, entityID(n.EntityAt))
	}
	return fmt.Sprintf("/%s/%s", repoHandle, slug)
}

// the web app routes issues and pulls by their record key, but the entity is
// often stored as the record's full at-uri
func entityID(entity string) string {
	if uri, err := syntax.ParseATURI(entity); err == nil && uri.RecordKey() != "" {
		return uri.RecordKey().String()
	}
	return entity
}

func Category(t NotificationType) string {
	for _, st := range SocialNotificationTypes {
		if st == t {
			return "social"
		}
	}
	return "work"
}

type NotificationPreferences struct {
	ID                 int64
	UserDid            syntax.DID
	RepoStarred        bool
	IssueCreated       bool
	IssueCommented     bool
	PullCreated        bool
	PullCommented      bool
	Followed           bool
	UserMentioned      bool
	EmailNotifications bool
	IssueClosed        bool
	PullMerged         bool
}

func (prefs *NotificationPreferences) ShouldNotify(t NotificationType) bool {
	switch t {
	case NotificationTypeRepoStarred:
		return prefs.RepoStarred
	case NotificationTypeIssueCreated:
		return prefs.IssueCreated
	case NotificationTypeIssueCommented:
		return prefs.IssueCommented
	case NotificationTypePullCreated:
		return prefs.PullCreated
	case NotificationTypePullCommented:
		return prefs.PullCommented
	case NotificationTypeFollowed:
		return prefs.Followed
	case NotificationTypeUserMentioned:
		return prefs.UserMentioned
	case NotificationTypeIssueClosed:
		return prefs.IssueClosed
	case NotificationTypeIssueReopen:
		return prefs.IssueCreated
	case NotificationTypePullMerged, NotificationTypePullClosed:
		return prefs.PullMerged
	case NotificationTypePullReopen:
		return prefs.PullCreated
	case NotificationTypeOrgMemberInvited:
		return true
	default:
		return false
	}
}

func DefaultNotificationPreferences(user syntax.DID) *NotificationPreferences {
	return &NotificationPreferences{
		UserDid:            user,
		RepoStarred:        true,
		IssueCreated:       true,
		IssueCommented:     true,
		PullCreated:        true,
		PullCommented:      true,
		Followed:           true,
		UserMentioned:      true,
		EmailNotifications: false,
		IssueClosed:        true,
		PullMerged:         true,
	}
}
