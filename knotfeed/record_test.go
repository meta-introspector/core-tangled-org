package knotfeed

import (
	"bytes"
	"encoding/hex"
	"slices"
	"strings"
	"testing"

	cbg "github.com/whyrusleeping/cbor-gen"
)

const frozenPushedHex = "a4637368617828616261626162616261626162616261626162616261626162616261626162616261626162616261626524747970657273682e74616e676c65642e6769742e7265666d782d746e676c2d656469746f726e6469643a706c633a6c696d70657473782d746e676c2d707573682d6f7074696f6e738167736b69702d6369"

const frozenBareHex = "a2637368617840636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646524747970657273682e74616e676c65642e6769742e726566"

func TestDecodeRefRecordReadsTheFrozenRecordBytes(t *testing.T) {
	for _, tt := range []struct {
		name        string
		hex         string
		wantSha     string
		wantEditor  string
		wantOptions []string
	}{
		{"pushed", frozenPushedHex, strings.Repeat("ab", 20), "did:plc:limpet", []string{"skip-ci"}},
		{"catch-up", frozenBareHex, strings.Repeat("cd", 32), "", nil},
	} {
		t.Run(tt.name, func(t *testing.T) {
			data, err := hex.DecodeString(tt.hex)
			if err != nil {
				t.Fatalf("frozen hex: %v", err)
			}
			rec, err := DecodeRefRecord(data)
			if err != nil {
				t.Fatalf("DecodeRefRecord: %v", err)
			}
			if rec.Sha != tt.wantSha {
				t.Fatalf("Sha = %q, want %q", rec.Sha, tt.wantSha)
			}
			if rec.Editor != tt.wantEditor {
				t.Fatalf("Editor = %q, want %q", rec.Editor, tt.wantEditor)
			}
			if !slices.Equal(rec.PushOptions, tt.wantOptions) {
				t.Fatalf("PushOptions = %v, want %v", rec.PushOptions, tt.wantOptions)
			}
		})
	}
}

func TestDecodeRefRecordRefusesMalformedRecords(t *testing.T) {
	var out bytes.Buffer
	if err := cbg.CborWriteHeader(&out, cbg.MajMap, 1); err != nil {
		t.Fatalf("map header: %v", err)
	}
	writeText(&out, "x-tngl-push-options")
	if err := cbg.CborWriteHeader(&out, cbg.MajArray, 1<<32); err != nil {
		t.Fatalf("array header: %v", err)
	}
	for _, data := range [][]byte{
		{0xa1, 0x63, 'a', 'b', 0x00},
		out.Bytes(),
	} {
		if _, err := DecodeRefRecord(data); err == nil {
			t.Fatalf("DecodeRefRecord accepted % x", data)
		}
	}
}

func TestEscapeRefnameRulesTheRkey(t *testing.T) {
	for _, tt := range []struct {
		refname string
		want    string
		wantOK  bool
	}{
		{"refs/heads/main", "refs~2fheads~2fmain", true},
		{"refs/heads/~x", "refs~2fheads~2f~7ex", true},
		{strings.Repeat("/", 79), strings.Repeat("~2f", 79), true},
		{strings.Repeat("/", 80), "", false},
	} {
		rkey, ok := EscapeRefname(tt.refname)
		if ok != tt.wantOK || (ok && rkey != tt.want) {
			t.Fatalf("EscapeRefname(%q) = %q, %v", tt.refname, rkey, ok)
		}
	}
}

func TestUnescapeRkeyRoundTripsPlainAndEscapedRefnames(t *testing.T) {
	for _, refname := range []string{
		"refs/heads/main",
		"main",
		"refs/tags/v1.0.0+build",
		"refs/heads/feature/foo_bar-squid.conch",
		"refs/heads/~tilde",
		"refs/heads/ branch with spaces ",
		"refs/heads/日本語ブランチ",
		"refs/heads/emoji-🍀",
	} {
		rkey, ok := EscapeRefname(refname)
		if !ok {
			t.Fatalf("EscapeRefname refused %q", refname)
		}
		decoded, ok := UnescapeRkey(rkey)
		if !ok {
			t.Fatalf("UnescapeRkey refused %q", rkey)
		}
		if decoded != refname {
			t.Fatalf("round trip of %q answered %q", refname, decoded)
		}
	}
}

func TestUnescapeRkeyRefusesMalformedKeys(t *testing.T) {
	for _, rkey := range []string{
		"refs~2fheads~",
		"refs~2fheads~2",
		"refs~2fheads~zz",
		"refs~2fhea ds",
		"refs~ff",
	} {
		if decoded, ok := UnescapeRkey(rkey); ok {
			t.Fatalf("UnescapeRkey(%q) = %q, want refusal", rkey, decoded)
		}
	}
}
