package knotfeed

import (
	"bytes"
	"fmt"
	"strings"
	"unicode/utf8"

	cbg "github.com/whyrusleeping/cbor-gen"
)

const maxPushOptions = 64
const GitRefCollection = "sh.tangled.git.ref"

const mstKeyBudget = 256

const MaxRefRkeyBytes = mstKeyBudget - len(GitRefCollection) - 1

const hexDigits = "0123456789abcdef"

func plainByte(b byte) bool {
	switch {
	case b >= 'A' && b <= 'Z', b >= 'a' && b <= 'z', b >= '0' && b <= '9':
		return true
	case b == '-', b == '_':
		return true
	default:
		return false
	}
}

func allPlain(s string) bool {
	for i := range len(s) {
		if !plainByte(s[i]) {
			return false
		}
	}
	return true
}

func EscapeRefname(refname string) (string, bool) {
	out := make([]byte, 0, len(refname))
	for i := range len(refname) {
		b := refname[i]
		if plainByte(b) {
			out = append(out, b)
			continue
		}
		out = append(out, '~', hexDigits[b>>4], hexDigits[b&0x0f])
	}
	rkey := string(out)
	if len(rkey) > MaxRefRkeyBytes {
		return "", false
	}
	return rkey, true
}

func UnescapeRkey(rkey string) (string, bool) {
	if !strings.Contains(rkey, "~") {
		return rkey, allPlain(rkey)
	}
	var out []byte
	rest := rkey
	for {
		idx := strings.IndexByte(rest, '~')
		if idx < 0 {
			if !allPlain(rest) {
				return "", false
			}
			if !utf8.Valid(out) {
				return "", false
			}
			return string(append(out, rest...)), true
		}
		head, chunk := rest[:idx], rest[idx+1:]
		if !allPlain(head) || len(chunk) < 2 {
			return "", false
		}
		hi, ok := nibble(chunk[0])
		if !ok {
			return "", false
		}
		lo, ok := nibble(chunk[1])
		if !ok {
			return "", false
		}
		out = append(out, head...)
		out = append(out, hi<<4|lo)
		rest = chunk[2:]
	}
}

func nibble(b byte) (byte, bool) {
	switch {
	case b >= '0' && b <= '9':
		return b - '0', true
	case b >= 'a' && b <= 'f':
		return b - 'a' + 10, true
	default:
		return 0, false
	}
}

type RefRecord struct {
	Sha         string
	Editor      string
	PushOptions []string
}

func DecodeRefRecord(data []byte) (RefRecord, error) {
	var rec RefRecord
	r := bytes.NewReader(data)
	maj, count, err := cbg.CborReadHeader(r)
	if err != nil {
		return rec, err
	}
	if maj != cbg.MajMap {
		return rec, fmt.Errorf("expected a cbor map, got major type %d", maj)
	}
	for range count {
		key, err := cbg.ReadString(r)
		if err != nil {
			return rec, err
		}
		switch key {
		case "sha":
			if rec.Sha, err = cbg.ReadString(r); err != nil {
				return rec, err
			}
		case "x-tngl-editor":
			if rec.Editor, err = cbg.ReadString(r); err != nil {
				return rec, err
			}
		case "x-tngl-push-options":
			if rec.PushOptions, err = readStringArray(r); err != nil {
				return rec, err
			}
		default:
			if err := skipValue(r, 0); err != nil {
				return rec, err
			}
		}
	}
	if rec.Sha == "" {
		return rec, fmt.Errorf("ref record is missing its sha")
	}
	return rec, nil
}

func readStringArray(r *bytes.Reader) ([]string, error) {
	maj, count, err := cbg.CborReadHeader(r)
	if err != nil {
		return nil, err
	}
	if maj != cbg.MajArray {
		return nil, fmt.Errorf("expected a cbor array, got major type %d", maj)
	}
	if count > maxPushOptions {
		return nil, fmt.Errorf("push options array claims %d entries", count)
	}
	out := make([]string, 0, count)
	for range count {
		s, err := cbg.ReadString(r)
		if err != nil {
			return nil, err
		}
		out = append(out, s)
	}
	return out, nil
}
