package namespace

import (
	"errors"
	"fmt"
	"strings"

	"github.com/distribution/reference"
	"gopkg.in/yaml.v3"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
)

type workflowManifest struct {
	Steps []struct {
		Command     string            `yaml:"command"`
		Name        string            `yaml:"name"`
		Environment map[string]string `yaml:"environment"`
	} `yaml:"steps"`
	Image        string            `yaml:"image"`
	Dependencies []string          `yaml:"dependencies"`
	Environment  map[string]string `yaml:"environment"`
	Namespace    struct {
		Workspace string   `yaml:"workspace"`
		Machine   string   `yaml:"machine"`
		Selectors []string `yaml:"selectors"`
		Nix       bool     `yaml:"nix"`
		KVM       *bool    `yaml:"kvm"`
	} `yaml:"namespace"`
}

type plan struct {
	workspace   nsapi.WorkspaceID
	shape       nsapi.Shape
	host        host
	image       string
	selectors   []nsapi.Selector
	kvm         bool
	environment map[string]string
	steps       []Step
}

type defaults struct {
	shape nsapi.Shape
	image string
}

func parseManifest(raw string, d defaults) (plan, error) {
	invalid := func(err error) (plan, error) {
		return plan{}, engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonWorkflowInvalid, err)
	}
	var m workflowManifest
	if err := engine.DescribeManifestError(raw, m); err != nil {
		return invalid(err)
	}
	if err := yaml.Unmarshal([]byte(raw), &m); err != nil {
		return invalid(err)
	}
	workspace := nsapi.WorkspaceID(strings.TrimSpace(m.Namespace.Workspace))
	if workspace == "" {
		return invalid(errors.New("`namespace.workspace` is required.\n\nRun `nsc workspace describe` to get your `tenant_id`, and set it as `namespace.workspace` in your workflow file."))
	}
	shape := d.shape
	if m.Namespace.Machine != "" {
		var err error
		if shape, err = nsapi.ParseShape(m.Namespace.Machine); err != nil {
			return invalid(err)
		}
	}
	h := hosts[shape.OS]
	selectors := make([]nsapi.Selector, 0, len(m.Namespace.Selectors))
	for _, s := range m.Namespace.Selectors {
		sel, err := nsapi.ParseSelector(s)
		if err != nil {
			return invalid(err)
		}
		selectors = append(selectors, sel)
	}
	image := strings.TrimSpace(m.Image)
	switch {
	case !h.runsContainer() && image != "":
		return invalid(fmt.Errorf("On `%[1]s`, `image` is not a supported field.\n\n`%[1]s` machines run steps directly on the machine, not in a container. Choose the machine's base image with `namespace.selectors` instead.", shape.OS))
	case h.runsContainer() && image == "":
		image = d.image
	case h.runsContainer():
		if _, err := reference.ParseNormalizedNamed(image); err != nil {
			return invalid(fmt.Errorf("`%s` is not a valid image reference.\n\n`image` should look like `docker.io/library/debian:bookworm`. The parser said: %w.", image, err))
		}
	}
	kvm := h.hasKVM(shape.Arch)
	if m.Namespace.KVM != nil {
		kvm = *m.Namespace.KVM
	}
	if kvm && !h.hasKVM(shape.Arch) {
		return invalid(fmt.Errorf("On `%s/%s`, KVM is not available.\n\nOnly `linux/amd64` machines have `/dev/kvm`. Remove `namespace.kvm`, or set it to `false`.", shape.OS, shape.Arch))
	}

	var steps []Step
	if m.Namespace.Nix || (!h.runsContainer() && len(m.Dependencies) > 0) {
		steps = append(steps, nixStep(h, nixInstaller))
	}
	if len(m.Dependencies) > 0 {
		steps = append(steps, dependencyStep(m.Dependencies, h.profile))
	}
	for _, s := range m.Steps {
		steps = append(steps, Step{name: s.Name, command: s.Command, environment: s.Environment, kind: models.StepKindUser})
	}
	return plan{
		workspace:   workspace,
		shape:       shape,
		host:        h,
		image:       image,
		selectors:   selectors,
		kvm:         kvm,
		environment: m.Environment,
		steps:       steps,
	}, nil
}

func (p plan) instanceSpec(purpose string) nsapi.InstanceSpec {
	spec := nsapi.InstanceSpec{Shape: p.shape, Selectors: p.selectors, Purpose: purpose}
	if p.host.runsContainer() {
		spec.Container = &nsapi.ContainerSpec{Name: p.host.container, Image: p.image, Entrypoint: []string{"sleep", "infinity"}}
		if p.kvm {
			spec.Container.Devices = []string{"/dev/kvm"}
		}
	}
	return spec
}

func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}
