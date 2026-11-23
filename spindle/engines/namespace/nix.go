package namespace

import (
	_ "embed"
	"strings"

	"tangled.org/core/spindle/models"
)

const (
	unstableFlake = "github:nixos/nixpkgs/nixos-unstable"
	nixInstaller  = "https://install.determinate.systems/nix"
)

var (
	//go:embed scripts/install-nix-linux.sh
	installNixLinux string
	//go:embed scripts/install-nix-macos.sh
	installNixMacOS string
)

func nixStep(h host, installer string, cached bool) Step {
	env := map[string]string{"TANGLED_NIX_INSTALLER": installer}
	if !h.runsContainer() {
		if cached {
			env["TANGLED_NIX_VOLUME"] = h.nixVolume
		}
		return Step{name: "Install Nix", kind: models.StepKindSystem, command: installNixMacOS, environment: env}
	}
	env["TANGLED_UID"] = h.uid
	env["TANGLED_HOME"] = h.home
	return Step{name: "Install Nix", kind: models.StepKindSystem, command: installNixLinux, environment: env, root: true}
}

func dependencyStep(deps []string, profile string) Step {
	refs := make([]string, len(deps))
	for i, dep := range deps {
		if !strings.Contains(dep, "#") {
			dep = "nixpkgs#" + dep
		}
		if rest, ok := strings.CutPrefix(dep, "unstable#"); ok {
			dep = unstableFlake + "#" + rest
		}
		refs[i] = shellQuote(dep)
	}
	return Step{
		name: "Install dependencies",
		kind: models.StepKindSystem,
		command: "nix --extra-experimental-features 'nix-command flakes' profile add --profile " + profile + " " +
			strings.Join(refs, " "),
		environment: map[string]string{"NIX_NO_COLOR": "1"},
	}
}
