package db

import (
	"crypto/sha256"
	"time"

	"tangled.org/core/deliberi/models"
)

const emailCols = `id, did, email, verified, is_primary, verification_code, last_sent, created`

func scanEmail(row interface{ Scan(...any) error }) (models.Email, error) {
	var email models.Email
	var created, lastSent string
	if err := row.Scan(
		&email.ID, &email.Did, &email.Address, &email.Verified, &email.Primary,
		&email.VerificationCode, &lastSent, &created,
	); err != nil {
		return models.Email{}, err
	}
	var err error
	email.CreatedAt, err = time.Parse(time.RFC3339, created)
	if err != nil {
		return models.Email{}, err
	}
	parsedTime, err := time.Parse(time.RFC3339, lastSent)
	if err != nil {
		return models.Email{}, err
	}
	email.LastSent = &parsedTime
	return email, nil
}

func GetPrimaryEmail(e Execer, did string) (models.Email, error) {
	query := `select ` + emailCols + `
		from emails
		where did = ? and is_primary = true
	`
	return scanEmail(e.QueryRow(query, did))
}

func GetEmail(e Execer, did string, em string) (models.Email, error) {
	query := `select ` + emailCols + `
		from emails
		where did = ? and email = ?
	`
	return scanEmail(e.QueryRow(query, did, em))
}

func GetDidForEmail(e Execer, em string) (string, error) {
	query := `
		select did
		from emails
		where email = ?
	`
	var did string
	err := e.QueryRow(query, em).Scan(&did)
	if err != nil {
		return "", err
	}
	return did, nil
}

func GetVerifiedEmailAddresses(e Execer, did string) ([]string, error) {
	return queryStrings(e, `
		select lower(email)
		from emails
		where did = ? and verified = 1
		order by lower(email)
		limit 250`, did)
}

func GetVerificationCodeForEmail(e Execer, did string, email string) (string, error) {
	query := `
		select verification_code
		from emails
		where did = ? and email = ?
	`
	var code string
	err := e.QueryRow(query, did, email).Scan(&code)
	if err != nil {
		return "", err
	}
	return code, nil
}

func CheckEmailExists(e Execer, did string, email string) (bool, error) {
	query := `
		select count(*)
		from emails
		where did = ? and email = ?
	`
	var count int
	err := e.QueryRow(query, did, email).Scan(&count)
	if err != nil {
		return false, err
	}
	return count > 0, nil
}

func CheckEmailExistsAtAll(e Execer, email string) (bool, error) {
	query := `
		select count(*)
		from emails
		where email = ?
	`
	var count int
	err := e.QueryRow(query, email).Scan(&count)
	if err != nil {
		return false, err
	}
	return count > 0, nil
}

func GetEmailByToken(e Execer, token string) (models.Email, error) {
	query := `
		select did, email, verified, is_primary, verification_code
		from emails
		where verification_code = ?
		limit 1
	`
	var email models.Email
	err := e.QueryRow(query, token).Scan(&email.Did, &email.Address, &email.Verified, &email.Primary, &email.VerificationCode)
	if err != nil {
		return models.Email{}, err
	}
	return email, nil
}

func AddEmail(e Execer, email models.Email) error {
	countQuery := `
		select count(*)
		from emails
		where did = ?
	`
	var count int
	err := e.QueryRow(countQuery, email.Did).Scan(&count)
	if err != nil {
		return err
	}

	if count == 0 {
		email.Primary = true
	}

	query := `
		insert into emails (did, email, verified, is_primary, verification_code)
		values (?, ?, ?, ?, ?)
	`
	_, err = e.Exec(query, email.Did, email.Address, email.Verified, email.Primary, email.VerificationCode)
	return err
}

func DeleteEmail(e Execer, did string, email string) error {
	query := `
		delete from emails
		where did = ? and email = ?
	`
	_, err := e.Exec(query, did, email)
	return err
}

func DeleteAccountEmails(e Execer, did string) ([]string, error) {
	return queryStrings(e, `delete from emails where did = ? returning email`, did)
}

func MarkEmailVerified(e Execer, did string, email string) error {
	query := `
		update emails
		set verified = true
		where did = ? and email = ?
	`
	_, err := e.Exec(query, did, email)
	return err
}

func MakeEmailPrimary(e Execer, did string, email string) error {
	query1 := `
		update emails
		set is_primary = false
		where did = ?
	`
	_, err := e.Exec(query1, did)
	if err != nil {
		return err
	}

	query2 := `
		update emails
		set is_primary = true
		where did = ? and email = ?
	`
	_, err = e.Exec(query2, did, email)
	return err
}

func GetAllEmails(e Execer, did string) ([]models.Email, error) {
	query := `select 0 as id, did, email, verified, is_primary, verification_code, last_sent, created
		from emails
		where did = ?
	`
	rows, err := e.Query(query, did)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	var emails []models.Email
	for rows.Next() {
		email, err := scanEmail(rows)
		if err != nil {
			return nil, err
		}
		emails = append(emails, email)
	}
	return emails, nil
}

func InsertUnverifiedEmail(e Execer, did string, email string, code string) error {
	query := `
		insert into emails (did, email, verified, is_primary, verification_code)
		values (?, ?, 0, 0, ?)
	`
	_, err := e.Exec(query, did, email, code)
	return err
}

func CountVerifiedEmails(e Execer, did string) (int, error) {
	query := `
		select count(*)
		from emails
		where did = ? and verified = true
	`
	var count int
	err := e.QueryRow(query, did).Scan(&count)
	return count, err
}

func ClaimEmailVerification(e Execer, email string, cooldown time.Duration) (bool, error) {
	now := time.Now()
	if _, err := e.Exec(`delete from email_verification_cooldowns where last_sent <= ?`, now.Add(-cooldown).UnixNano()); err != nil {
		return false, err
	}
	digest := sha256.Sum256([]byte(email))
	result, err := e.Exec(`insert into email_verification_cooldowns (address_hash, last_sent) values (?, ?)
		on conflict(address_hash) do nothing`, digest[:], now.UnixNano())
	if err != nil {
		return false, err
	}
	n, err := result.RowsAffected()
	return n != 0, err
}

func ReleaseEmailVerification(e Execer, email string) error {
	digest := sha256.Sum256([]byte(email))
	_, err := e.Exec(`delete from email_verification_cooldowns where address_hash = ?`, digest[:])
	return err
}

func RefreshVerificationCode(e Execer, did, email, code string, cooldown time.Duration) (bool, error) {
	query := `
		update emails
		set verification_code = ?,
			last_sent = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
		where did = ? and email = ? and verified = false and last_sent <= ?
	`
	cutoff := time.Now().UTC().Add(-cooldown).Format(time.RFC3339)
	result, err := e.Exec(query, code, did, email, cutoff)
	if err != nil {
		return false, err
	}
	n, err := result.RowsAffected()
	return n != 0, err
}
