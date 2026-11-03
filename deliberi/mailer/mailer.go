package mailer

import (
	"errors"
	"fmt"
	"log/slog"
	"strings"

	"tangled.org/core/deliberi/config"
	appviewemail "tangled.org/core/deliberi/email"
)

type Sender struct {
	apiKey              string
	from                string
	newsletterSegmentId string
	logger              *slog.Logger
}

type Message struct {
	To      string
	Subject string
	Text    string
	Html    string
	Headers map[string]string
}

func New(resend config.ResendConfig, logger *slog.Logger) *Sender {
	return &Sender{
		apiKey:              resend.ApiKey,
		from:                resend.SentFrom,
		newsletterSegmentId: resend.NewsletterSegmentId,
		logger:              logger,
	}
}

// Domain is what message ids minted for this sender end in
func (s *Sender) Domain() string {
	_, domain, _ := strings.Cut(s.from, "@")
	return domain
}

// Send delivers one email. with no Resend key it prints to stdout instead of
// sending, and reports success so callers proceed normally in dev.
func (s *Sender) Send(msg Message) error {
	from := "Tangled <" + s.from + ">"

	if s.apiKey == "" {
		s.logger.Info("resend api key unset; writing email to stdout", "to", msg.To, "subject", msg.Subject)
		var headers strings.Builder
		for k, v := range msg.Headers {
			fmt.Fprintf(&headers, "%s: %s\n", strings.ToLower(k), v)
		}
		fmt.Printf("\n=== deliberi email (stdout, no resend key) ===\nfrom: %s\nto:   %s\nsubject: %s\n%s\n%s\n===============================================\n\n", from, msg.To, msg.Subject, headers.String(), msg.Text)
		return nil
	}

	return appviewemail.SendEmail(appviewemail.Email{
		APIKey:  s.apiKey,
		From:    from,
		To:      msg.To,
		Subject: msg.Subject,
		Text:    msg.Text,
		Html:    msg.Html,
		Headers: msg.Headers,
	})
}

var ErrNewsletterUnconfigured = errors.New("resend api key or newsletter segment id unset")

// resend owns the mailing list itself
func (s *Sender) AddNewsletterContact(addr string) error {
	if s.apiKey == "" || s.newsletterSegmentId == "" {
		return ErrNewsletterUnconfigured
	}
	return appviewemail.AddNewsletterContact(s.apiKey, s.newsletterSegmentId, addr)
}
