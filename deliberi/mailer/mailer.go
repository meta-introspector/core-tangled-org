package mailer

import (
	"errors"
	"fmt"
	"log/slog"

	appviewemail "tangled.org/core/deliberi/email"
	"tangled.org/core/deliberi/config"
)

type Sender struct {
	apiKey              string
	from                string
	newsletterSegmentId string
	logger              *slog.Logger
}

func New(resend config.ResendConfig, logger *slog.Logger) *Sender {
	return &Sender{
		apiKey:              resend.ApiKey,
		from:                resend.SentFrom,
		newsletterSegmentId: resend.NewsletterSegmentId,
		logger:              logger,
	}
}

// Send delivers one email. with no Resend key it prints to stdout instead of
// sending, and reports success so callers proceed normally in dev.
func (s *Sender) Send(to, subject, text, html string) error {
	from := "Tangled <" + s.from + ">"

	if s.apiKey == "" {
		s.logger.Info("resend api key unset; writing email to stdout", "to", to, "subject", subject)
		fmt.Printf("\n=== deliberi email (stdout, no resend key) ===\nfrom: %s\nto:   %s\nsubject: %s\n\n%s\n===============================================\n\n", from, to, subject, text)
		return nil
	}

	return appviewemail.SendEmail(appviewemail.Email{
		APIKey:  s.apiKey,
		From:    from,
		To:      to,
		Subject: subject,
		Text:    text,
		Html:    html,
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
