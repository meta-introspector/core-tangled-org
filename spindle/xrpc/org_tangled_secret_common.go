package xrpc

import "fmt"

const (
	maxSecretKeyLen   = 50
	maxSecretValueLen = 4096
)

func validateOrgSecretKey(key string) error {
	if len(key) < 1 || len(key) > maxSecretKeyLen {
		return fmt.Errorf("secret key length must be between 1 and %d", maxSecretKeyLen)
	}
	return nil
}
