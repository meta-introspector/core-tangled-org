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
	Image        string              `yaml:"image"`
	Dependencies []string            `yaml:"dependencies"`
	Cache        []models.CacheEntry `yaml:"cache"`
	Environment  map[string]string   `yaml:"environment"`
	Namespace    struct {
		Workspace string   `yaml:"workspace"`
		Machine   string   `yaml:"machine"`
		Selectors []string `yaml:"selectors"`
		Nix       bool     `yaml:"nix"`
		KVM       *bool    `yaml:"kvm"`
		Cache     struct {
			Size   int  `yaml:"size"`
			Nix    bool `yaml:"nix"`
			Images bool `yaml:"images"`
		} `yaml:"cache"`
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
	cache       cacheOptions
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

	entries := m.Cache
	if err := models.ValidateCacheEntries(entries); err != nil {
		return invalid(err)
	}
	cc := m.Namespace.Cache
	if cc.Size < 0 {
		return invalid(fmt.Errorf("`namespace.cache.size` is %d.\n\nIt's the size of each cache volume in GB, so it has to be positive.", cc.Size))
	}
	size := cc.Size
	if size == 0 {
		size = defaultCacheSizeGB
	}
	if cc.Images && !h.runsContainer() {
		return invalid(fmt.Errorf("On `%[1]s`, `namespace.cache.images` is not supported.\n\n`%[1]s` machines pull no image; steps run on the machine itself.", shape.OS))
	}
	if cc.Nix && h.runsContainer() {
		if strings.TrimSpace(m.Image) == "" {
			return invalid(errors.New("`namespace.cache.nix` needs an `image` without Nix.\n\nThe cache volume is mounted at `/nix`, which hides any Nix the image brings, including the default image's. Set `image` to one without Nix, like `docker.io/library/buildpack-deps:trixie`; the engine installs Nix onto the volume."))
		}
		if named, err := reference.ParseNormalizedNamed(image); err == nil && named.Name() == "docker.io/nixos/nix" {
			return invalid(fmt.Errorf("`namespace.cache.nix` can't be used with `%s`.\n\nThe cache volume is mounted at `/nix`, which hides the Nix this image brings. Use an image without Nix, like `docker.io/library/buildpack-deps:trixie`; the engine installs Nix onto the volume.", image))
		}
	}

	var steps []Step
	if m.Namespace.Nix || cc.Nix || (!h.runsContainer() && len(m.Dependencies) > 0) {
		steps = append(steps, nixStep(h, nixInstaller, cc.Nix))
	}
	if len(m.Dependencies) > 0 {
		steps = append(steps, dependencyStep(m.Dependencies, h.profile))
	}
	if len(entries) > 0 {
		steps = append(steps, restoreStep(entries, h.cacheMount))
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
		cache:       cacheOptions{entries: entries, sizeMB: int64(size) * 1024, nix: cc.Nix, images: cc.Images},
	}, nil
}

func (p plan) instanceSpec(purpose, repoDID, workflow string) nsapi.InstanceSpec {
	spec := nsapi.InstanceSpec{Shape: p.shape, Selectors: p.selectors, Purpose: purpose}
	if p.host.runsContainer() {
		spec.Container = &nsapi.ContainerSpec{Name: p.host.container, Image: p.image, Entrypoint: []string{"sleep", "infinity"}}
		if p.kvm {
			spec.Container.Devices = []string{"/dev/kvm"}
		}
	}
	p.attachCaches(&spec, repoDID, workflow)
	return spec
}

func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}
