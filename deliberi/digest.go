package deliberi

import (
	"bytes"
	"context"
	"fmt"
	"html/template"
	"log/slog"
	"strings"
	gotemplate "text/template"
	"time"

	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/emailtemplate"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
	"tangled.org/core/idresolver"
)

const digestTextTmpl = `Hi {{.RecipientHandle}},

You have {{.Count}} new {{if eq .Count 1}}notification{{else}}notifications{{end}} on Tangled:

{{range .Groups}}- {{wrap 70 "  " .Header}}{{if .EntityRef}}
  {{wrap 70 "  " .EntityRef}}{{end}}
  {{.URL}}
{{end}}{{if .HasMore}}
View all {{.Count}} notifications: {{.NotificationsURL}}
{{end}}---
Manage notification settings: {{.SettingsURL}}
`

const digestBodyHTMLTmpl = `<p style="font-size:15px;line-height:24px;margin:0 0 8px 0;">Hi {{.RecipientHandle}},</p>
<p style="font-size:15px;line-height:24px;margin:0 0 16px 0;">You have {{.Count}} new {{if eq .Count 1}}notification{{else}}notifications{{end}} on Tangled:</p>
<table width="100%" cellpadding="0" cellspacing="0" role="presentation" style="border-top:1px solid #e5e5e5;">
  {{range .Groups}}
  <tr>
    <td style="padding:12px 0;border-bottom:1px solid #e5e5e5;">
      <a href="{{.URL}}" style="text-decoration:none;color:#0a0a0a;display:block;">
        <table cellpadding="0" cellspacing="0" width="100%" role="presentation">
          <tr>
            <td style="width:16px;vertical-align:top;padding-top:2px;">
              <img src="{{.IconURL}}" width="16" height="16" alt="" style="display:block;border:0;">
            </td>
            <td style="padding-left:8px;">
              <p style="margin:0;font-size:13px;line-height:20px;color:#0a0a0a;"><span style="font-weight:500;">{{.Actor}}</span> {{.Phrase}}</p>
              {{if .EntityRef}}<p style="margin:0;font-size:13px;line-height:20px;color:#737373;">{{.EntityRef}}</p>{{end}}
            </td>
          </tr>
        </table>
      </a>
    </td>
  </tr>
  {{end}}
</table>
{{if .HasMore}}
<p style="font-size:13px;line-height:20px;margin:16px 0 0 0;">
  <a href="{{.NotificationsURL}}" style="color:#0a0a0a;text-decoration:underline;">View all {{.Count}} notifications</a>
</p>
{{end}}
<p style="font-size:13px;line-height:20px;margin:24px 0 0 0;">
  <a href="{{.SettingsURL}}" style="color:#525252;text-decoration:underline;">Manage notification settings</a>
</p>`

const digestMaxGroups = 10

type digestGroup struct {
	IconURL   string
	Actor     string
	Phrase    string
	Header    string
	EntityRef string
	URL       string
}

type digestData struct {
	RecipientHandle  string
	Count            int
	Groups           []digestGroup
	HasMore          bool
	NotificationsURL string
	SettingsURL      string
}

func notifPhrase(n *models.Notification, repo string) string {
	switch n.Type {
	case models.NotificationTypeIssueCreated:
		return "opened an issue on " + repo
	case models.NotificationTypeIssueCommented:
		return "commented on an issue on " + repo
	case models.NotificationTypePullCreated:
		return "created a PR on " + repo
	case models.NotificationTypePullCommented:
		return "commented on a PR on " + repo
	case models.NotificationTypeIssueClosed:
		return "closed an issue on " + repo
	case models.NotificationTypeIssueReopen:
		return "reopened an issue on " + repo
	case models.NotificationTypePullMerged:
		return "merged a PR on " + repo
	case models.NotificationTypePullClosed:
		return "closed a PR on " + repo
	case models.NotificationTypePullReopen:
		return "reopened a PR on " + repo
	case models.NotificationTypeUserMentioned:
		if n.EntityKind == models.EntityKindPull {
			return "mentioned you on a pull request in " + repo
		}
		return "mentioned you on an issue in " + repo
	default:
		return "updated " + repo
	}
}

func notifEntityRef(n *models.Notification) string {
	return n.EntityTitle
}

func wordwrap(width int, indent, text string) string {
	words := strings.Fields(text)
	if len(words) == 0 {
		return text
	}
	var b strings.Builder
	col := 0
	for i, w := range words {
		if i == 0 {
			b.WriteString(w)
			col = len(w)
			continue
		}
		if col+1+len(w) > width {
			b.WriteString("\n" + indent)
			b.WriteString(w)
			col = len(indent) + len(w)
		} else {
			b.WriteByte(' ')
			b.WriteString(w)
			col += 1 + len(w)
		}
	}
	return b.String()
}

type Dispatcher struct {
	db        *deldb.DB
	sender    *mailer.Sender
	baseURL   string
	assetsURL string
	resolver  *idresolver.Resolver
	logger    *slog.Logger
	batchWait time.Duration
	interval  time.Duration

	textTmpl *gotemplate.Template
	htmlTmpl *template.Template
}

func NewDispatcher(database *deldb.DB, sender *mailer.Sender, resend config.ResendConfig, baseURL string, resolver *idresolver.Resolver, logger *slog.Logger, dev bool) *Dispatcher {
	batchWait := 10 * time.Minute
	interval := 5 * time.Minute
	if dev {
		batchWait = 30 * time.Second
		interval = 15 * time.Second
	}
	return &Dispatcher{
		db:        database,
		sender:    sender,
		baseURL:   strings.TrimRight(baseURL, "/"),
		assetsURL: strings.TrimRight(resend.AssetsURL, "/") + "/",
		resolver:  resolver,
		logger:    logger,
		batchWait: batchWait,
		interval:  interval,
		textTmpl:  gotemplate.Must(gotemplate.New("digest-text").Funcs(gotemplate.FuncMap{"wrap": wordwrap}).Parse(digestTextTmpl)),
		htmlTmpl:  template.Must(template.New("digest-body").Parse(digestBodyHTMLTmpl)),
	}
}

func (d *Dispatcher) Start(ctx context.Context) {
	d.logger.Info("email dispatcher started", "interval", d.interval, "batchWait", d.batchWait)
	ticker := time.NewTicker(d.interval)
	defer ticker.Stop()
	for {
		select {
		case <-ticker.C:
			d.dispatch(ctx)
		case <-ctx.Done():
			d.logger.Info("email dispatcher stopped")
			return
		}
	}
}

func (d *Dispatcher) dispatch(ctx context.Context) {
	cutoff := time.Now().Add(-d.batchWait)
	recipients, err := deldb.GetPendingEmailDigestRecipients(d.db, cutoff)
	if err != nil {
		d.logger.Error("email dispatcher: failed to get recipients", "err", err)
		return
	}
	for _, did := range recipients {
		if err := d.sendDigest(ctx, did, cutoff); err != nil {
			d.logger.Error("email dispatcher: failed to send digest", "did", did, "err", err)
		}
	}
}

func (d *Dispatcher) sendDigest(ctx context.Context, recipientDid string, cutoff time.Time) error {
	em, err := deldb.GetPrimaryEmail(d.db, recipientDid)
	if err != nil || !em.Verified {
		return nil
	}

	notifs, err := deldb.GetPendingNotificationsForEmailDigest(d.db, recipientDid, cutoff)
	if err != nil {
		return fmt.Errorf("get pending notifications: %w", err)
	}
	if len(notifs) == 0 {
		return nil
	}

	handle := recipientDid
	if id, err := d.resolver.ResolveIdent(ctx, recipientDid); err == nil && !id.Handle.IsInvalidHandle() {
		handle = id.Handle.String()
	}

	subject, text, html, err := d.renderDigest(ctx, handle, notifs)
	if err != nil {
		return fmt.Errorf("render digest: %w", err)
	}

	// collect ids before sending so notifications arriving mid-send are not
	// marked emailed.
	ids := make([]int64, len(notifs))
	for i, n := range notifs {
		ids[i] = n.ID
	}

	if err := d.sender.Send(em.Address, subject, text, html); err != nil {
		return fmt.Errorf("send email: %w", err)
	}

	d.logger.Info("email dispatcher: digest sent", "did", recipientDid, "notifications", len(notifs))

	if err := deldb.MarkEmailed(d.db, ids); err != nil {
		d.logger.Error("email dispatcher: failed to mark emailed", "did", recipientDid, "err", err)
	}
	return nil
}

func (d *Dispatcher) renderDigest(ctx context.Context, recipientHandle string, notifs []*models.Notification) (subject, text, html string, err error) {
	count := len(notifs)

	shown := notifs
	if len(shown) > digestMaxGroups {
		shown = shown[:digestMaxGroups]
	}

	groups := make([]digestGroup, 0, len(shown))
	for _, n := range shown {
		actorHandle := n.ActorDid
		if id, err2 := d.resolver.ResolveIdent(ctx, n.ActorDid); err2 == nil && !id.Handle.IsInvalidHandle() {
			actorHandle = id.Handle.String()
		}

		repoStr := ""
		if n.RepoDid != "" {
			repoHandle := n.RepoOwnerHandle(d.resolver)
			if n.RepoName != "" {
				repoStr = repoHandle + "/" + n.RepoName
			} else {
				repoStr = repoHandle
			}
		}

		phrase := notifPhrase(n, repoStr)
		groups = append(groups, digestGroup{
			IconURL:   d.assetsURL + n.Icon() + ".png",
			Actor:     actorHandle,
			Phrase:    phrase,
			Header:    actorHandle + " " + phrase,
			EntityRef: notifEntityRef(n),
			URL:       d.baseURL + n.URL(d.resolver),
		})
	}

	data := digestData{
		RecipientHandle:  recipientHandle,
		Count:            count,
		Groups:           groups,
		HasMore:          count > digestMaxGroups,
		NotificationsURL: d.baseURL + "/notifications",
		SettingsURL:      d.baseURL + "/settings/notifications",
	}

	switch {
	case count > digestMaxGroups:
		subject = fmt.Sprintf("[%s] %d+ notifications", recipientHandle, digestMaxGroups)
	case count == 1:
		subject = fmt.Sprintf("[%s] 1 notification", recipientHandle)
	default:
		subject = fmt.Sprintf("[%s] %d notifications", recipientHandle, count)
	}

	var textBuf bytes.Buffer
	if err = d.textTmpl.Execute(&textBuf, data); err != nil {
		return
	}
	text = textBuf.String()

	var htmlBuf bytes.Buffer
	if err = d.htmlTmpl.Execute(&htmlBuf, data); err != nil {
		return
	}
	html = emailtemplate.Shell("Tangled notifications", htmlBuf.String(), d.assetsURL)
	return
}
