package nsapi

import (
	"encoding/json"
	"fmt"
	"log/slog"
	"net/url"
	"strconv"
	"strings"
	"time"
)

// WorkspaceID is the id of a namespace workspace, the tenant_id that nsc workspace describe prints
type WorkspaceID string

// InstanceID is the id namespace gives an instance when it creates it
type InstanceID string

// ContainerName is the name of a container on a linux instance
type ContainerName string

// Token is a bearer token for one workspace
//
// it never prints, logs or marshals its value, so it is safe to put in errors
// and log lines
type Token struct{ bearer *string }

// NewToken wraps a bearer token
func NewToken(bearer string) Token { return Token{bearer: &bearer} }

// IsZero reports if the token holds no value
func (t Token) IsZero() bool { return t.bearer == nil || *t.bearer == "" }

// Equal reports if both tokens hold the same value, a zero token equals no token
func (t Token) Equal(o Token) bool {
	return !t.IsZero() && !o.IsZero() && *t.bearer == *o.bearer
}

func (Token) String() string               { return "nsapi.Token(redacted)" }
func (Token) GoString() string             { return "nsapi.Token(redacted)" }
func (Token) LogValue() slog.Value         { return slog.StringValue("redacted") }
func (Token) MarshalText() ([]byte, error) { return []byte("redacted"), nil }

// OS is the operating system of a machine
type OS uint8

const (
	Linux OS = iota + 1
	MacOS
)

func (o OS) String() string {
	switch o {
	case Linux:
		return "linux"
	case MacOS:
		return "macos"
	}
	return "os(" + strconv.Itoa(int(o)) + ")"
}

func parseOS(s string) (OS, bool) {
	switch s {
	case "linux":
		return Linux, true
	case "macos":
		return MacOS, true
	}
	return 0, false
}

// Arch is the cpu architecture of a machine
type Arch uint8

const (
	AMD64 Arch = iota + 1
	ARM64
)

func (a Arch) String() string {
	switch a {
	case AMD64:
		return "amd64"
	case ARM64:
		return "arm64"
	}
	return "arch(" + strconv.Itoa(int(a)) + ")"
}

func parseArch(s string) (Arch, bool) {
	switch s {
	case "amd64":
		return AMD64, true
	case "arm64":
		return ARM64, true
	}
	return 0, false
}

// Shape is the size and platform of a machine, written os/arch:CPUxGB
type Shape struct {
	OS        OS
	Arch      Arch
	VCPU      int32
	MemoryMiB int32
}

// ParseShape reads a shape like linux/amd64:2x4, the error says what is wrong
// in words a workflow author can act on
func ParseShape(s string) (Shape, error) {
	platform, size, ok := strings.Cut(s, ":")
	osName, archName, ok2 := strings.Cut(platform, "/")
	cpu, mem, ok3 := strings.Cut(size, "x")
	if !ok || !ok2 || !ok3 {
		return Shape{}, fmt.Errorf("`%s` is not a valid machine specifier.\n\n`namespace.machine` should be of the form `os/arch:CPUxGB`, such as `linux/amd64:2x4`.", s)
	}
	o, ok := parseOS(osName)
	if !ok {
		return Shape{}, fmt.Errorf("`%s` is not a valid OS specifier.\n\nValid specifiers are:\n- `linux`\n- `macos`", osName)
	}
	a, ok := parseArch(archName)
	if !ok {
		return Shape{}, fmt.Errorf("`%s` is not a valid arch specifier.\n\nValid specifiers are:\n- `amd64`\n- `arm64`", archName)
	}
	vcpu, err := strconv.ParseInt(cpu, 10, 32)
	if err != nil || vcpu < 1 {
		return Shape{}, fmt.Errorf("`%s` is not a valid vCPU count.\n\nThe vCPU count is a whole number, 1 or more, such as the `2` in `linux/amd64:2x4`.", cpu)
	}
	gb, err := strconv.ParseInt(mem, 10, 32)
	if err != nil || gb < 1 || gb > 1024 {
		return Shape{}, fmt.Errorf("`%s` is not a valid memory size.\n\nThe memory size is a whole number of GB from 1 to 1024, such as the `4` in `linux/amd64:2x4`.", mem)
	}
	return Shape{OS: o, Arch: a, VCPU: int32(vcpu), MemoryMiB: int32(gb * 1024)}, nil
}

func (s Shape) String() string {
	return fmt.Sprintf("%s/%s:%dx%d", s.OS, s.Arch, s.VCPU, s.MemoryMiB/1024)
}

// Selector is a label that picks a base image, like macos.version=26.x
type Selector struct{ Name, Value string }

// ParseSelector reads a selector of the form name=value
func ParseSelector(s string) (Selector, error) {
	name, value, ok := strings.Cut(s, "=")
	if !ok || name == "" || value == "" {
		return Selector{}, fmt.Errorf("`%s` is not a valid selector.\n\nSelectors in `namespace.selectors` are of the form `name=value`, such as `macos.version=26.x`.", s)
	}
	return Selector{Name: name, Value: value}, nil
}

func (s Selector) String() string { return s.Name + "=" + s.Value }

// Grant is a permission in a trust relationship, in the json form nsc takes
type Grant struct {
	ResourceType string   `json:"resource_type"`
	ResourceID   string   `json:"resource_id"`
	Actions      []string `json:"actions"`
}

// JSON gives the grant as nsc auth trust-relationships add --grant takes it
func (g Grant) JSON() string {
	b, err := json.Marshal(g)
	if err != nil {
		panic(err)
	}
	return string(b)
}

// Instance is a machine that namespace created
//
// CommandEndpoint is where commands for it go, which can be a different region
// from the compute endpoint
type Instance struct {
	ID              InstanceID
	URL             string
	CommandEndpoint *url.URL
	Deadline        time.Time
}

// ContainerSpec is the container a linux instance runs
//
// Entrypoint keeps the container up while commands run in it. a Job container
// ends the instance when its entrypoint exits, and namespace saves its cache
// volumes only when that exit code is 0
type ContainerSpec struct {
	Name       ContainerName
	Image      string
	Entrypoint []string
	Devices    []string
	Volumes    []VolumeSpec
	Job        bool
}

// VolumeSpec is a cache volume
//
// each machine keeps its own copy of a tag, so a new instance gets the copy of
// the machine it lands on, or an empty volume
type VolumeSpec struct {
	MountPoint string
	Tag        string
	SizeMB     int64
}

// InstanceSpec is what Client.Create asks namespace for
//
// Volumes mount on the machine itself, for macos. linux mounts go on the
// container. ImageCache keeps pulled images across instances. Deadline ends the
// instance even if no one destroys it
type InstanceSpec struct {
	Shape      Shape
	Selectors  []Selector
	Container  *ContainerSpec
	Volumes    []VolumeSpec
	ImageCache *VolumeSpec
	Deadline   time.Time
	Purpose    string
}

// Command is a process to run on an instance
//
// Container is empty to run on the machine itself
type Command struct {
	Args      []string
	Env       map[string]string
	Cwd       string
	Container ContainerName
}

// Status is the state of an instance
type Status uint8

const (
	StatusUnknown Status = iota
	StatusPending
	StatusCreating
	StatusRunning
	StatusDestroyed
	StatusDestroying
	StatusSuspending
	StatusSuspended
	StatusError
)

func (s Status) String() string {
	switch s {
	case StatusPending:
		return "pending"
	case StatusCreating:
		return "creating"
	case StatusRunning:
		return "running"
	case StatusDestroyed:
		return "destroyed"
	case StatusDestroying:
		return "destroying"
	case StatusSuspending:
		return "suspending"
	case StatusSuspended:
		return "suspended"
	case StatusError:
		return "error"
	}
	return "unknown"
}

// ShutdownReason is one reason namespace gives for an instance that stopped
type ShutdownReason struct {
	ErrorCode             int32
	Message               string
	Container             ContainerName
	ContainerFailedReason string
}

// Description is what Client.Describe tells about an instance
type Description struct {
	Instance        Instance
	Status          Status
	ShutdownReasons []ShutdownReason
}
