package workflow

import (
	"slices"
	"strings"
	"testing"
)

const sharedFile = `workflows:
  test:
    when:
      - event: push
        branch: main
    engine: namespace
    namespace: {machine: linux/amd64:8x16}
    steps:
      - name: test
        command: zig build test
  lint:
    when:
      - event: pull_request
        branch: main
    engine: nixery
    steps:
      - name: lint
        command: zig fmt --check .
`

func pushToMain() TriggerMetadata {
	return TriggerMetadata{Kind: string(TriggerKindPush), Push: &PushTriggerData{Ref: "refs/heads/main"}}
}

func TestAFileWithoutWorkflowsCompilesAsItAlwaysHas(t *testing.T) {
	raw := RawPipeline{{Name: "ci.yml", Contents: []byte("when: [{event: push, branch: main}]\nengine: nixery\n")}}
	c := Compiler{Trigger: pushToMain()}
	spec := c.Compile(c.Parse(raw))
	if c.Diagnostics.IsErr() || len(spec.Workflows) != 1 {
		t.Fatalf("workflows %v, diagnostics %v", spec.Workflows, c.Diagnostics)
	}
	w := spec.Workflows[0]
	if w.Name != "ci.yml" || w.File != "" || w.Raw != string(raw[0].Contents) {
		t.Fatalf("got %+v, want the file unchanged under its own name", w)
	}
}

func TestEachWorkflowInAFileRunsAsIfItWereItsOwnFile(t *testing.T) {
	raw := RawPipeline{
		{Name: "ci.yml", Contents: []byte(sharedFile)},
		{Name: "docs.yml", Contents: []byte("when: [{event: push, branch: main}]\nengine: nixery\n")},
	}
	c := Compiler{Trigger: pushToMain()}
	spec := c.Compile(c.Parse(raw))
	if c.Diagnostics.IsErr() {
		t.Fatalf("diagnostics %v", c.Diagnostics.Errors)
	}
	var names []string
	for _, w := range spec.Workflows {
		names = append(names, w.Name)
	}
	// lint only runs on pull requests, so a push skips it like it would a file
	if !slices.Equal(names, []string{"test", "docs.yml"}) {
		t.Fatalf("workflows %v, want test and docs.yml", names)
	}
	test := spec.Workflows[0]
	if test.Engine != "namespace" || test.File != "ci.yml" {
		t.Fatalf("got %+v, want the namespace workflow from ci.yml", test)
	}
	// engines read their own keys from Raw, so it has to be the entry alone
	if !strings.Contains(test.Raw, "linux/amd64:8x16") || strings.Contains(test.Raw, "zig fmt") || strings.Contains(test.Raw, "workflows:") {
		t.Fatalf("raw = %q, want only the test workflow", test.Raw)
	}
	parsed, err := FromFile(test.Name, []byte(test.Raw))
	if err != nil || len(parsed.When) != 1 || parsed.Engine != "namespace" {
		t.Fatalf("the entry's raw doesn't parse back: %+v, %v", parsed, err)
	}
}

func TestExpandKeepsTheOrderTheFileWrote(t *testing.T) {
	out, diags := Expand(RawPipeline{{Name: "ci.yml", Contents: []byte("workflows:\n  zeta: {engine: dummy}\n  alpha: {engine: dummy}\n  mid: {engine: dummy}\n")}})
	if diags.IsErr() {
		t.Fatal(diags.Errors)
	}
	var names []string
	for _, w := range out {
		names = append(names, w.Name)
	}
	if !slices.Equal(names, []string{"zeta", "alpha", "mid"}) {
		t.Fatalf("names %v, want the file's order", names)
	}
}

func TestExpandRefusesAmbiguousFiles(t *testing.T) {
	for name, contents := range map[string]string{
		"other top-level keys": "engine: nixery\nworkflows:\n  a: {engine: dummy}\n",
		"workflows not a map":  "workflows: [a, b]\n",
		"empty workflows":      "workflows: {}\n",
		"entry not a map":      "workflows:\n  a: run this\n",
		"name with a slash":    "workflows:\n  a/b: {engine: dummy}\n",
		"name starting a dot":  "workflows:\n  .a: {engine: dummy}\n",
	} {
		out, diags := Expand(RawPipeline{{Name: "ci.yml", Contents: []byte(contents)}})
		if !diags.IsErr() || len(out) != 0 {
			t.Errorf("%s: got %d workflows and errors %v, want the file refused", name, len(out), diags.Errors)
		}
	}
}

func TestANameClaimedTwiceKeepsTheFirst(t *testing.T) {
	out, diags := Expand(RawPipeline{
		{Name: "a.yml", Contents: []byte("workflows:\n  build: {engine: dummy}\n  test: {engine: dummy}\n")},
		{Name: "b.yml", Contents: []byte("workflows:\n  test: {engine: nixery}\n")},
		{Name: "build", Contents: []byte("engine: dummy\n")},
	})
	if len(diags.Errors) != 2 {
		t.Fatalf("errors %v, want one for each repeated name", diags.Errors)
	}
	if len(out) != 2 || out[1].Name != "test" || out[1].File != "a.yml" {
		t.Fatalf("got %+v, want build and test from a.yml", out)
	}
}

func TestAnUnparseableFileStillFailsInFromFile(t *testing.T) {
	c := Compiler{Trigger: pushToMain()}
	c.Parse(RawPipeline{{Name: "ci.yml", Contents: []byte("when: [\n")}})
	if len(c.Diagnostics.Errors) != 1 || c.Diagnostics.Errors[0].Path != "ci.yml" {
		t.Fatalf("errors %v, want one for ci.yml", c.Diagnostics.Errors)
	}
}
