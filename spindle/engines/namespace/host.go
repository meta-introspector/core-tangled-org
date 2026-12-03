package namespace

import (
	_ "embed"
	"path"
	"strings"

	"tangled.org/core/spindle/engines/namespace/nsapi"
)

//go:embed scripts/prepare-linux.sh
var prepareLinux string

type host struct {
	container                nsapi.ContainerName
	shell                    []string
	stepFlag                 string
	uid                      string
	workspace, home, profile string
	extraPath                string
	prelude                  string
	cacheMount, nixVolume    string
}

var hosts = map[nsapi.OS]host{
	nsapi.Linux: {
		container:  "job",
		shell:      []string{"bash"},
		stepFlag:   "-c",
		uid:        "1000",
		workspace:  "/tangled/workspace",
		home:       "/tangled/home",
		profile:    "/tangled/profile",
		extraPath:  "/nix/var/nix/profiles/default/bin",
		cacheMount: "/tangled/cache",
		nixVolume:  "/nix",
	},
	nsapi.MacOS: {
		shell: []string{
			"/usr/bin/sudo", "--preserve-env", "/bin/launchctl", "asuser", "501",
			"/usr/bin/sudo", "--preserve-env", "-H", "-u", "runner", "/bin/bash",
		},
		stepFlag:   "-lc",
		workspace:  "/Users/runner/tangled/workspace",
		profile:    "/Users/runner/tangled/profile",
		extraPath:  "/nix/var/nix/profiles/default/bin",
		prelude:    `export TMPDIR="${TMPDIR:-$(getconf DARWIN_USER_TEMP_DIR)}"`,
		cacheMount: "/Volumes/tangled-cache",
		nixVolume:  "/Volumes/tangled-nix",
	},
}

func (h host) runsContainer() bool { return h.container != "" }

func (h host) hasKVM(arch nsapi.Arch) bool { return h.runsContainer() && arch == nsapi.AMD64 }

func (h host) asUser() []string {
	if h.uid == "" {
		return nil
	}
	return []string{"chroot", "--userspec=" + h.uid + ":" + h.uid, "--skip-chdir", "/"}
}

func (h host) command(flag, script string, env map[string]string, cwd string, root bool) nsapi.Command {
	var args []string
	if !root {
		args = h.asUser()
	}
	args = append(append(args, h.shell...), flag, script)
	return nsapi.Command{Args: args, Env: env, Cwd: cwd, Container: h.container}
}

func (h host) prepare() nsapi.Command {
	if !h.runsContainer() {
		return h.command(h.stepFlag, "mkdir -p "+shellQuote(h.workspace), nil, "/", false)
	}
	return h.command(h.stepFlag, prepareLinux, map[string]string{
		"TANGLED_UID":   h.uid,
		"TANGLED_HOME":  h.home,
		"TANGLED_DIRS":  strings.Join([]string{h.workspace, h.home, path.Dir(h.profile)}, " "),
		"TANGLED_TREES": strings.Join([]string{"/nix", h.cacheMount}, " "),
	}, "/", true)
}

// a cached /nix outlives the run, so an earlier run's steps could have put a git there
func (h host) clonePath(nixCached bool) string {
	system := "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
	if nixCached {
		return system
	}
	return system + ":" + h.extraPath
}

// unlike step, the profile isn't on PATH, env is all the clone gets and it skips the login shell's startup files
func (h host) clone(script string, env map[string]string) nsapi.Command {
	if h.prelude != "" {
		script = h.prelude + "\n" + script
	}
	return h.command("-c", script, env, h.workspace, false)
}

func (h host) step(script string, env map[string]string, root bool) nsapi.Command {
	if h.home != "" && !root {
		env["HOME"] = h.home
	}
	lines := []string{"export PATH=" + h.profile + "/bin:" + h.extraPath + ":$PATH"}
	if h.prelude != "" {
		lines = append(lines, h.prelude)
	}
	return h.command(h.stepFlag, strings.Join(append(lines, script), "\n"), env, h.workspace, root)
}
