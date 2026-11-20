package nsapi

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log/slog"
	"strings"
	"testing"
)

func TestATokenNeverPrintsItsValue(t *testing.T) {
	tok := NewToken("s3cret-bearer")
	held := struct {
		tok   Token
		Token Token
	}{tok, tok}
	var logged bytes.Buffer
	slog.New(slog.NewJSONHandler(&logged, nil)).Info("x", "token", tok)
	text, _ := tok.MarshalText()
	js, _ := json.Marshal(map[string]Token{"t": tok})
	for _, out := range []string{
		fmt.Sprint(tok), fmt.Sprintf("%v %+v %#v %s %q", tok, tok, tok, tok, tok),
		fmt.Sprintf("%v %+v %#v", held, held, held),
		fmt.Sprintf("%v %+v", &held, []Token{tok}),
		logged.String(), string(text), string(js),
	} {
		if strings.Contains(out, "s3cret") {
			t.Errorf("printed the token: %s", out)
		}
	}
}

func TestTokenEquality(t *testing.T) {
	if !NewToken("a").Equal(NewToken("a")) || NewToken("a").Equal(NewToken("b")) || (Token{}).Equal(Token{}) {
		t.Fatal("tokens compare by value, and an empty token equals nothing")
	}
}

func TestParseShape(t *testing.T) {
	for in, want := range map[string]Shape{
		"linux/amd64:2x4":  {OS: Linux, Arch: AMD64, VCPU: 2, MemoryMiB: 4096},
		"macos/arm64:6x14": {OS: MacOS, Arch: ARM64, VCPU: 6, MemoryMiB: 14336},
	} {
		got, err := ParseShape(in)
		if err != nil || got != want {
			t.Errorf("ParseShape(%q) = %v, %v, want %v", in, got, err, want)
		}
		if got.String() != in {
			t.Errorf("%v prints as %q, want %q", got, got.String(), in)
		}
	}
	for _, in := range []string{"", "big", "linux/amd64", "linux:2x4", "windows/amd64:2x4", "linux/riscv64:2x4", "linux/amd64:0x4", "linux/amd64:2x0", "linux/amd64:2x2048", "linux/amd64:ax4"} {
		if _, err := ParseShape(in); err == nil {
			t.Errorf("ParseShape(%q) took it", in)
		}
	}
}

func TestParseSelector(t *testing.T) {
	got, err := ParseSelector("macos.version=26.x")
	if err != nil || got != (Selector{Name: "macos.version", Value: "26.x"}) || got.String() != "macos.version=26.x" {
		t.Fatalf("ParseSelector = %v, %v", got, err)
	}
	for _, in := range []string{"", "macos.version", "=26.x", "macos.version="} {
		if _, err := ParseSelector(in); err == nil {
			t.Errorf("ParseSelector(%q) took it", in)
		}
	}
}

func TestGrantJSON(t *testing.T) {
	g := Grant{ResourceType: "instance", ResourceID: "*", Actions: []string{"create", "get", "destroy", "exec"}}
	if want := `{"resource_type":"instance","resource_id":"*","actions":["create","get","destroy","exec"]}`; g.JSON() != want {
		t.Fatalf("JSON() = %s, want %s", g.JSON(), want)
	}
}

func TestParseEndpointWantsHTTPS(t *testing.T) {
	if _, err := ParseEndpoint("https://us.compute.namespaceapis.com"); err != nil {
		t.Fatal(err)
	}
	for _, in := range []string{"", "http://us.compute.namespaceapis.com", "us.compute.namespaceapis.com", "https://"} {
		if _, err := ParseEndpoint(in); err == nil {
			t.Errorf("ParseEndpoint(%q) took it", in)
		}
	}
}
