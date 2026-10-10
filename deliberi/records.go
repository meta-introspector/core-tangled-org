package deliberi

import "tangled.org/core/deliberi/models"

// api/org_tangled has no bindings for these records yet, so decode only the
// fields the ingester reads
const (
	repoManifestNSID = "org.tangled.repo.manifest"
	ticketNSID       = "org.tangled.track.ticket"
	commentNSID      = "org.tangled.feed.comment"
	starNSID         = "org.tangled.feed.star"
	followNSID       = "org.tangled.graph.follow"

	starRepoType = "org.tangled.feed.star#repo"
)

type markdownText struct {
	Text string `json:"text"`
}

type repoDeclaration struct {
	Owner string `json:"owner"`
	Name  string `json:"name"`
}

type repoManifest struct {
	Declaration *repoDeclaration `json:"declaration"`
}

// repo-owned records (tickets, comments) live in the repo's account; the knot
// stamps the writing user into x-tngl-editor
type ticketRecord struct {
	Title        *markdownText `json:"title"`
	Body         *markdownText `json:"body"`
	TargetBranch *string       `json:"targetBranch"`
	Editor       string        `json:"x-tngl-editor"`
}

func (t *ticketRecord) kind() models.EntityKind {
	if t.TargetBranch != nil {
		return models.EntityKindPull
	}
	return models.EntityKindIssue
}

func (t *ticketRecord) title() string {
	if t.Title == nil {
		return ""
	}
	return t.Title.Text
}

type commentRecord struct {
	Subject *struct {
		Uri string `json:"uri"`
	} `json:"subject"`
	Body   *markdownText `json:"body"`
	Editor string        `json:"x-tngl-editor"`
}

type starRecord struct {
	Subject *struct {
		Type     string `json:"$type"`
		Identity string `json:"identity"`
	} `json:"subject"`
}

func bodyText(m *markdownText) string {
	if m == nil {
		return ""
	}
	return m.Text
}

// matches bobbin: a record without an editor is attributed to the repo
func editorOr(editor, repoDid string) string {
	if editor == "" {
		return repoDid
	}
	return editor
}
