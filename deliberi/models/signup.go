package models

import "time"

type InflightSignup struct {
	Id                int64
	Email             string
	InviteCode        string
	VerificationToken string
	Created           time.Time
	// ISO-8601 (UTC) last sent; gates the email throttle.
	LastSent string
}
