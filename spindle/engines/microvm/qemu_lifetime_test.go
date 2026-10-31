//go:build linux

package microvm

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

// the test binary stands in for qemu: it serves qmp on the inherited socket
// and reports the given status until it is killed
const (
	fakeQEMUEnv     = "SPINDLE_FAKE_QEMU_STATUS"
	fakeQEMUPIDFile = "SPINDLE_FAKE_QEMU_PIDFILE"
)

func runFakeQEMU(status string) {
	_ = os.WriteFile(os.Getenv(fakeQEMUPIDFile), []byte(strconv.Itoa(os.Getpid())), 0o644)
	l, err := net.FileListener(os.NewFile(qemuExtraFD, "qmp"))
	if err != nil {
		os.Exit(1)
	}
	for {
		conn, err := l.Accept()
		if err != nil {
			os.Exit(1)
		}
		go serveFakeQMP(conn, status)
	}
}

func serveFakeQMP(conn net.Conn, status string) {
	defer conn.Close()
	enc := json.NewEncoder(conn)
	dec := json.NewDecoder(conn)
	_ = enc.Encode(map[string]any{"QMP": map[string]any{
		"version":      map[string]any{"qemu": map[string]int{"major": 9}},
		"capabilities": []string{},
	}})
	for {
		var cmd struct {
			Execute string `json:"execute"`
		}
		if err := dec.Decode(&cmd); err != nil {
			return
		}
		var ret any = map[string]any{}
		if cmd.Execute == "query-status" {
			ret = map[string]any{"status": status, "running": status == "running"}
		}
		_ = enc.Encode(map[string]any{"return": ret})
	}
}

func fakeQEMUConfig(t *testing.T, status string) (QEMUConfig, string) {
	t.Helper()
	self, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	bin := t.TempDir()
	if err := os.Symlink(self, filepath.Join(bin, "qemu-system-fake")); err != nil {
		t.Fatal(err)
	}
	pidFile := filepath.Join(t.TempDir(), "qemu.pid")
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv(fakeQEMUEnv, status)
	t.Setenv(fakeQEMUPIDFile, pidFile)
	t.Cleanup(func() {
		if pid, err := readFakeQEMUPID(pidFile); err == nil {
			_ = syscall.Kill(pid, syscall.SIGKILL)
		}
	})
	return QEMUConfig{
		Image:       ImageSpec{Arch: "fake", MemoryMiB: 64, VCPUs: 1},
		BootTimeout: 5 * time.Second,
		CID:         minGuestCID,
		WorkDir:     t.TempDir(),
	}, pidFile
}

func readFakeQEMUPID(path string) (int, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return 0, err
	}
	return strconv.Atoi(strings.TrimSpace(string(raw)))
}

func processGone(pid int) bool {
	return errors.Is(syscall.Kill(pid, 0), syscall.ESRCH)
}

func TestStartQEMUOutlivesItsContextUntilClose(t *testing.T) {
	cfg, pidFile := fakeQEMUConfig(t, "running")
	ctx, cancel := context.WithCancel(context.Background())
	vm, err := StartQEMU(ctx, cfg, slog.Default())
	if err != nil {
		cancel()
		t.Fatal(err)
	}
	h := vm.(*QEMUVMHandle)
	pid, err := readFakeQEMUPID(pidFile)
	if err != nil || pid != h.Process.Pid {
		t.Fatalf("fake qemu pid = %d, %v, want %d", pid, err, h.Process.Pid)
	}

	cancel()
	select {
	case <-h.done:
		t.Fatal("qemu died with the context that started it")
	case <-time.After(500 * time.Millisecond):
	}

	if err := h.Close(); err != nil {
		t.Fatal(err)
	}
	select {
	case <-h.done:
	case <-time.After(5 * time.Second):
		t.Fatal("qemu still running after Close")
	}
	if !processGone(pid) {
		t.Fatalf("qemu process %d still exists after Close", pid)
	}
}

func TestStartQEMUKillsQEMUWhenStartFails(t *testing.T) {
	cfg, pidFile := fakeQEMUConfig(t, "guest-panicked")
	if _, err := StartQEMU(context.Background(), cfg, slog.Default()); err == nil || !strings.Contains(err.Error(), "guest-panicked") {
		t.Fatalf("StartQEMU() = %v, want the guest's unhealthy state", err)
	}
	pid, err := readFakeQEMUPID(pidFile)
	if err != nil {
		t.Fatal(err)
	}
	if !processGone(pid) {
		t.Fatalf("qemu process %d survived a failed start", pid)
	}
}
