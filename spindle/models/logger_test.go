package models

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const logTestRepo = "did:plc:repo"

func testWorkflowId(name string) WorkflowId {
	return WorkflowId{PipelineId: PipelineId("rkey1"), Name: name}
}

func readDataContents(t *testing.T, path string) []string {
	t.Helper()
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}

	var got []string
	for _, encoded := range strings.Split(strings.TrimSpace(string(raw)), "\n") {
		var line LogLine
		if err := json.Unmarshal([]byte(encoded), &line); err != nil {
			t.Fatalf("decode log line %q: %v", encoded, err)
		}
		got = append(got, line.Content)
	}
	return got
}

func TestWorkflowLogIsReadableOnlyByItsOwner(t *testing.T) {
	dir := t.TempDir()
	wid := testWorkflowId("build")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, nil)
	if err != nil {
		t.Fatal(err)
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}
	path := LogFilePath(dir, logTestRepo, wid)
	if other := LogFilePath(dir, "did:plc:other", wid); filepath.Dir(other) == filepath.Dir(path) {
		t.Fatal("the same workflow in another repo shares a log directory")
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm()&0o077 != 0 {
		t.Errorf("log mode = %o, want owner only", info.Mode().Perm())
	}
	dirInfo, err := os.Stat(filepath.Dir(path))
	if err != nil {
		t.Fatal(err)
	}
	if dirInfo.Mode().Perm()&0o077 != 0 {
		t.Errorf("log directory mode = %o, want owner only", dirInfo.Mode().Perm())
	}
}

func TestDataWriterMasksSecretSplitAcrossWrites(t *testing.T) {
	dir := t.TempDir()
	secret := "hunter2-super-secret-token"
	wid := testWorkflowId("mask")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{secret})
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")

	for _, ch := range strings.Split("prefix "+secret+" suffix", "") {
		if _, err := w.Write([]byte(ch)); err != nil {
			t.Fatal(err)
		}
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	raw, err := os.ReadFile(LogFilePath(dir, logTestRepo, wid))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(raw), secret) {
		t.Errorf("log contains raw secret: %s", raw)
	}
	if !strings.Contains(string(raw), "***") {
		t.Errorf("log does not contain masked marker: %s", raw)
	}
	// trailing bytes land in the final flush entry contiguously
	if !strings.Contains(string(raw), "suffix") {
		t.Errorf("log lost trailing output: %s", raw)
	}
	if got := strings.Join(readDataContents(t, LogFilePath(dir, logTestRepo, wid)), "\n"); got != "prefix *** suffix" {
		t.Errorf("masked output changed: %q", got)
	}
}

func TestDataWriterMasksSingleFrame(t *testing.T) {
	dir := t.TempDir()
	secret := "hunter2-super-secret-token"
	wid := testWorkflowId("frame")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{secret})
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")
	if _, err := w.Write([]byte("token is " + secret + " ok")); err != nil {
		t.Fatal(err)
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	raw, err := os.ReadFile(LogFilePath(dir, logTestRepo, wid))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(raw), secret) {
		t.Errorf("log contains raw secret: %s", raw)
	}
	if !strings.Contains(string(raw), "en is *** ok") {
		t.Errorf("masked entry mangled: %s", raw)
	}
}

func TestDataWriterNoMaskPassthrough(t *testing.T) {
	dir := t.TempDir()
	wid := testWorkflowId("plain")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, nil)
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")
	if _, err := w.Write([]byte("hello")); err != nil {
		t.Fatal(err)
	}
	if _, err := w.Write([]byte(" world")); err != nil {
		t.Fatal(err)
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	raw, err := os.ReadFile(LogFilePath(dir, logTestRepo, wid))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(raw), "hello") || !strings.Contains(string(raw), " world") {
		t.Errorf("log missing output: %s", raw)
	}
}

func TestDataWriterDoesNotSplitSafeFragmentsIntoLogLines(t *testing.T) {
	dir := t.TempDir()
	wid := testWorkflowId("line-boundaries")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{"a-secret-with-a-long-window"})
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")
	want := []string{
		"first line",
		"second line",
		"third line",
		"fourth line",
		"fifth line",
		"sixth line",
		"seventh line",
		"eighth line",
	}
	for _, line := range want {
		if _, err := w.Write([]byte(line + "\n")); err != nil {
			t.Fatal(err)
		}
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	got := readDataContents(t, LogFilePath(dir, logTestRepo, wid))

	if joined := strings.Join(got, "\n"); joined != strings.Join(want, "\n") {
		t.Fatalf("log content was split at masking window:\n got: %q\nwant: %q", joined, strings.Join(want, "\n"))
	}
}

func TestDataWriterEmitsShortLinesBeforeClose(t *testing.T) {
	dir := t.TempDir()
	wid := testWorkflowId("live")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{"q7Zp2LmX9vRt4KsW8nYb"})
	if err != nil {
		t.Fatal(err)
	}
	defer logger.Close()
	w := logger.DataWriter(0, "stdout")
	if _, err := w.Write([]byte("A=42\n")); err != nil {
		t.Fatal(err)
	}

	if got := readDataContents(t, LogFilePath(dir, logTestRepo, wid)); len(got) != 1 || got[0] != "A=42" {
		t.Fatalf("a finished line was held back until close: %q", got)
	}
}

func TestDataWriterMasksSecretSplitAcrossLines(t *testing.T) {
	dir := t.TempDir()
	wid := testWorkflowId("split-lines")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{"hunter2-super-secret-token", "line-one\nline-two"})
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")
	for _, chunk := range []string{"a hunter2-su", "per-secret-token b\nline-o", "ne\nline-t", "wo\n"} {
		if _, err := w.Write([]byte(chunk)); err != nil {
			t.Fatal(err)
		}
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	got := strings.Join(readDataContents(t, LogFilePath(dir, logTestRepo, wid)), "\n")
	if want := "a *** b\n***\n***"; got != want {
		t.Fatalf("secret split across writes was not masked: %q", got)
	}
}

func TestDataWriterMasksMultilineSecret(t *testing.T) {
	dir := t.TempDir()
	secret := "line-one\nline-two"
	wid := testWorkflowId("multiline-mask")
	logger, err := NewFileWorkflowLogger(dir, logTestRepo, wid, []string{secret})
	if err != nil {
		t.Fatal(err)
	}
	w := logger.DataWriter(0, "stdout")
	chunk := strings.Repeat("p", 40) + "\nline-one\nline-two\n" + strings.Repeat("t", 30) + "\nsuffix\n"
	if _, err := w.Write([]byte(chunk)); err != nil {
		t.Fatal(err)
	}
	if err := logger.Close(); err != nil {
		t.Fatal(err)
	}

	got := strings.Join(readDataContents(t, LogFilePath(dir, logTestRepo, wid)), "\n")
	want := strings.Repeat("p", 40) + "\n***\n***\n" + strings.Repeat("t", 30) + "\nsuffix"
	if got != want {
		t.Fatalf("multiline secret was not masked: %q", got)
	}
}
