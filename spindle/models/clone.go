package models

import (
	"fmt"
	"strings"

	"tangled.org/core/hostutil"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

type CloneStep struct {
	name     string
	kind     StepKind
	commands []string
}

func (s CloneStep) Name() string {
	return s.name
}

func (s CloneStep) Commands() []string {
	return s.commands
}

func (s CloneStep) Command() string {
	return strings.Join(s.commands, "\n")
}

func (s CloneStep) Kind() StepKind {
	return s.kind
}

// Env is all the clone runs with, in place of the workflow's env, secrets and profile, and git
// skips system and global config, so nothing the workflow or its image sets can see the token
func (s CloneStep) Env(path string, unlocked []secrets.UnlockedSecret) map[string]string {
	env := map[string]string{
		"PATH":                path,
		"LANG":                "C",
		"GIT_CONFIG_NOSYSTEM": "1",
		"GIT_CONFIG_GLOBAL":   "/dev/null",
		"GIT_TERMINAL_PROMPT": "0",
	}
	for _, secret := range unlocked {
		if secret.Key == CloneTokenEnvVar {
			env[CloneTokenEnvVar] = secret.Value
		}
	}
	return env
}

// BuildCloneStep generates git clone commands.
// The caller must ensure the current working directory is set to the desired
// workspace directory before executing these commands.
//
// The generated commands are, in a fresh HOME:
// - git init --object-format=sha1|sha256, over any .git already there
// - git remote add origin <url>
// - git fetch --depth=<d> --recurse-submodules=<yes|no> <sha>, with the token
// - git checkout FETCH_HEAD, with the token and lfs when git-lfs is on PATH
//
// Supports all trigger types (push, PR, manual) and clone options.
func BuildCloneStep(twf workflow.WorkflowSpec, tr workflow.TriggerMetadata, dev bool) CloneStep {
	if twf.Clone != nil && twf.Clone.Skip {
		return CloneStep{}
	}

	commitSHA, err := ExtractCommitSHA(tr)
	if err != nil {
		return CloneStep{
			kind:     StepKindSystem,
			name:     "Clone repository into workspace (error)",
			commands: []string{fmt.Sprintf("echo 'Failed to get clone info: %s' && exit 1", err.Error())},
		}
	}

	var objectFormat string
	switch len(commitSHA) {
	case 40:
		objectFormat = "sha1"
	case 64:
		objectFormat = "sha256"
	default:
		return CloneStep{
			kind:     StepKindSystem,
			name:     "Clone repository into workspace (error)",
			commands: []string{"echo 'Failed to determine repo object format' && exit 1"},
		}
	}

	repoURL := BuildRepoURL(tr.Repo)

	var cloneOpts workflow.CloneSpec
	if twf.Clone != nil {
		cloneOpts = *twf.Clone
	}
	fetchArgs := buildFetchArgs(cloneOpts, commitSHA)

	git := "git -c core.hooksPath=/dev/null"
	// In dev mode we point at Caddy via host-gateway with a self-signed cert,
	// so skip the TLS check for the fetch call.
	if dev {
		git += " -c http.sslVerify=false"
	}

	return CloneStep{
		kind: StepKindSystem,
		name: "Clone repository into workspace",
		commands: []string{
			`export HOME="$(mktemp -d)"`,
			`trap 'rm -rf "$HOME"' EXIT`,
			// a .git already in the workspace would bring its own config and hooks
			"rm -rf .git",
			fmt.Sprintf("git init --object-format=%s --template=", objectFormat),
			fmt.Sprintf("git remote add origin %s", repoURL),
			// only the gits that talk to the knot get the token, through their env and never a config
			// file, and only for the repo url, so submodules on other hosts never see it
			fmt.Sprintf(`clone_git() { if [ -n "${%[1]s:-}" ]; then GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=http.%[2]s.extraHeader GIT_CONFIG_VALUE_0="Authorization: Bearer $%[1]s" %[3]s "$@"; else %[3]s "$@"; fi; }`, CloneTokenEnvVar, repoURL, git),
			"clone_git fetch " + strings.Join(fetchArgs, " "),
			// the clone skips system config, so it sets up lfs itself, from the git-lfs on its own PATH,
			// and leaves the filters in the repo so later steps see the files clean.
			// lfs keeps its store in HOME because its error logs dump the env, token included
			fmt.Sprintf(`if command -v git-lfs >/dev/null 2>&1; then clone_git -c lfs.url=%s/info/lfs -c lfs.storage="$HOME/lfs" -c filter.lfs.process="git-lfs filter-process" -c filter.lfs.smudge="git-lfs smudge -- %%f" -c filter.lfs.required=true checkout FETCH_HEAD && git-lfs install --local --skip-repo >/dev/null; else %s checkout FETCH_HEAD; fi`, repoURL, git),
			"unset " + CloneTokenEnvVar,
		},
	}
}

func ExtractCommitSHA(tr workflow.TriggerMetadata) (string, error) {
	switch workflow.TriggerKind(tr.Kind) {
	case workflow.TriggerKindPush:
		if tr.Push == nil {
			return "", fmt.Errorf("push trigger metadata is nil")
		}
		return tr.Push.NewSha, nil

	case workflow.TriggerKindPullRequest:
		if tr.PullRequest == nil {
			return "", fmt.Errorf("pull request trigger metadata is nil")
		}
		return tr.PullRequest.SourceSha, nil

	case workflow.TriggerKindManual:
		if tr.Manual == nil {
			return "", fmt.Errorf("manual trigger metadata is nil")
		}
		return tr.Manual.Sha, nil

	case workflow.TriggerKindSchedule:
		if tr.Schedule == nil {
			return "", fmt.Errorf("schedule trigger metadata is nil")
		}
		return tr.Schedule.Sha, nil

	default:
		return "", fmt.Errorf("unknown trigger kind: %s", tr.Kind)
	}
}

// BuildRepoURL constructs the repository URL from repo metadata.
func BuildRepoURL(repo *workflow.TriggerRepo) string {
	if repo == nil || repo.RepoDid == nil {
		return ""
	}
	host, noSSL, _ := hostutil.ParseHostname(repo.Knot)
	scheme := "https"
	if noSSL {
		scheme = "http"
	}
	return fmt.Sprintf("%s://%s/%s", scheme, host, *repo.RepoDid)
}

// buildFetchArgs constructs the arguments for git fetch based on clone options
func buildFetchArgs(clone workflow.CloneSpec, sha string) []string {
	args := []string{}

	// Set fetch depth (default to 1 for shallow clone)
	depth := clone.Depth
	if depth == 0 {
		depth = 1
	}

	args = append(args, fmt.Sprintf("--depth=%d", depth))

	// Add submodules if requested
	if clone.Submodules {
		args = append(args, "--recurse-submodules=yes")
	}

	// Add tags if requested
	if clone.Tags {
		args = append(args, "--tags")
	}

	// Add remote and SHA
	args = append(args, "origin")
	if sha != "" {
		args = append(args, sha)
	}

	return args
}
