package gitutil

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"syscall"
	"time"
)

// git runs network work in child processes, so killing only git leaves them running

// WaitDelay stops waits on output held open by git's children
const WaitDelay = 10 * time.Second

// LC_ALL=C keeps git's messages in english, callers match on its stderr
func Command(ctx context.Context, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Env = os.Environ()
	config := egressConfig(ctx)
	if len(config) != 0 {
		// curl skips the proxy for hosts in these
		cmd.Env = append(cmd.Env, "NO_PROXY=", "no_proxy=")
	}
	if header, ok := httpHeaderConfig(ctx); ok {
		config = append(config, header)
	}
	if len(config) != 0 {
		cmd.Env = append(cmd.Env, fmt.Sprintf("GIT_CONFIG_COUNT=%d", len(config)))
		for n, entry := range config {
			cmd.Env = append(cmd.Env,
				fmt.Sprintf("GIT_CONFIG_KEY_%d=%s", n, entry.key),
				fmt.Sprintf("GIT_CONFIG_VALUE_%d=%s", n, entry.value))
		}
	}
	cmd.Env = append(cmd.Env, "LC_ALL=C")
	return Contain(cmd)
}

type configEntry struct{ key, value string }

type httpHeaderKey struct{}

type httpHeader struct {
	url    string
	header func() string
}

// header runs per git command to keep a short lived token fresh.
// env, not argv, because ps shows argv
func WithHTTPHeader(ctx context.Context, url string, header func() string) context.Context {
	return context.WithValue(ctx, httpHeaderKey{}, httpHeader{url, header})
}

func httpHeaderConfig(ctx context.Context) (configEntry, bool) {
	h, ok := ctx.Value(httpHeaderKey{}).(httpHeader)
	if !ok {
		return configEntry{}, false
	}
	value := h.header()
	if value == "" {
		return configEntry{}, false
	}
	return configEntry{"http." + h.url + ".extraHeader", value}, true
}

// Contain is for sandbox-rebuilt commands and direct git binaries
func Contain(cmd *exec.Cmd) *exec.Cmd {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.Setpgid = true
	cmd.WaitDelay = WaitDelay
	// exec rejects Cancel on commands not created with CommandContext
	if cmd.Cancel != nil {
		cmd.Cancel = func() error {
			if cmd.Process == nil {
				return nil
			}
			err := syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
			if err == syscall.ESRCH {
				return nil
			}
			return err
		}
	}
	return cmd
}

func Run(ctx context.Context, args ...string) error {
	var stderr bytes.Buffer
	cmd := Command(ctx, args...)
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("%w: %s", err, strings.TrimSpace(stderr.String()))
	}
	return nil
}

func Output(ctx context.Context, args ...string) ([]byte, error) {
	return output(Command(ctx, args...))
}

func OutputOffline(ctx context.Context, args ...string) ([]byte, error) {
	cmd := Command(ctx, args...)
	cmd.Env = append(cmd.Env, "GIT_NO_LAZY_FETCH=1")
	return output(cmd)
}

func output(cmd *exec.Cmd) ([]byte, error) {
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return nil, fmt.Errorf("%w: %s", err, strings.TrimSpace(stderr.String()))
	}
	return stdout.Bytes(), nil
}
