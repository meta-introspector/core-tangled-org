package namespace

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"strings"
	"sync"
	"time"

	computegrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/compute/v1beta/computev1betagrpc"
	iamgrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/iam/v1beta/iamv1betagrpc"
	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	iampb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/iam/v1beta"
	"buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/stdlib"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/types/known/durationpb"
	"google.golang.org/protobuf/types/known/timestamppb"
)

type machine struct {
	os, arch  string
	vcpu      int32
	memoryMiB int32
}

type instanceSpec struct {
	machine machine
	// a container from image, or the machine itself, which selectors choose the base of
	container bool
	image     string
	selectors []string
	deadline  time.Time
	purpose   string
}

type instance struct {
	id, url string
	// regional, it follows where the instance landed
	commandEndpoint string
	// whether commands run in the job container or on the machine
	container bool
}

// the namespace calls a run makes, a seam so tests can stand in for namespace
type cloud interface {
	exchange(ctx context.Context, workspace, idToken string, lifetime time.Duration) (string, error)
	create(ctx context.Context, token string, spec instanceSpec) (instance, error)
	run(ctx context.Context, token string, inst instance, command []string, env map[string]string, cwd string, stdout, stderr io.Writer) (int32, error)
	destroy(ctx context.Context, token, id string) error
}

type apiCloud struct {
	iamEndpoint     string
	computeEndpoint string

	mu    sync.Mutex
	conns map[string]*grpc.ClientConn
}

func newAPICloud(iamEndpoint, computeEndpoint string) *apiCloud {
	return &apiCloud{
		iamEndpoint:     iamEndpoint,
		computeEndpoint: computeEndpoint,
		conns:           map[string]*grpc.ClientConn{},
	}
}

// the oidc token is the credential, so the call carries no bearer
func (c *apiCloud) exchange(ctx context.Context, workspace, idToken string, lifetime time.Duration) (string, error) {
	conn, err := c.conn(c.iamEndpoint)
	if err != nil {
		return "", err
	}
	resp, err := iamgrpc.NewTokenServiceClient(conn).IssueTenantTokenWithOIDC(ctx, &iampb.IssueTenantTokenWithOIDCRequest{
		TenantId:  workspace,
		OidcToken: idToken,
		Duration:  durationpb.New(lifetime),
	})
	if err != nil {
		switch status.Code(err) {
		case codes.Unauthenticated, codes.PermissionDenied, codes.InvalidArgument, codes.NotFound, codes.FailedPrecondition:
			return "", fmt.Errorf("%w: %w", errExchangeRejected, err)
		}
		return "", err
	}
	if resp.GetBearerToken() == "" {
		return "", errors.New("namespace answered without a workspace token")
	}
	return resp.GetBearerToken(), nil
}

func (c *apiCloud) create(ctx context.Context, token string, spec instanceSpec) (instance, error) {
	conn, err := c.conn(c.computeEndpoint)
	if err != nil {
		return instance{}, err
	}
	req := &computepb.CreateInstanceRequest{
		Shape: &computepb.InstanceShape{
			VirtualCpu:      spec.machine.vcpu,
			MemoryMegabytes: spec.machine.memoryMiB,
			MachineArch:     spec.machine.arch,
			Os:              spec.machine.os,
		},
		DocumentedPurpose: spec.purpose,
		Deadline:          timestamppb.New(spec.deadline),
	}
	for _, s := range spec.selectors {
		name, value, _ := strings.Cut(s, "=")
		req.Shape.Selectors = append(req.Shape.Selectors, &stdlib.Label{Name: name, Value: value})
	}
	if spec.container {
		req.Containers = []*computepb.ContainerRequest{{
			Name:     containerName,
			ImageRef: spec.image,
			// the steps run through the command service, the container only has to stay up
			Entrypoint: []string{"sleep", "infinity"},
			// the machine is the run's alone, so its kvm goes to the steps, for
			// workflows that boot vms of their own
			Experimental: &computepb.ContainerRequest_ExperimentalFeatures{Devices: []string{"/dev/kvm"}},
		}}
	}
	resp, err := computegrpc.NewComputeServiceClient(conn).CreateInstance(bearer(ctx, token), req)
	if err != nil {
		return instance{}, classifyCreateError(err)
	}
	inst := instance{
		id:              resp.GetMetadata().GetInstanceId(),
		url:             resp.GetInstanceUrl(),
		commandEndpoint: resp.GetExtendedMetadata().GetCommandServiceEndpoint(),
		container:       spec.container,
	}
	if inst.id != "" && inst.commandEndpoint == "" {
		// nothing could run on it or find it to tear it down, so it goes now
		destroyCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), destroyTimeout)
		defer cancel()
		if err := c.destroy(destroyCtx, token, inst.id); err != nil {
			return instance{}, fmt.Errorf("namespace created instance %s without a command endpoint, and destroying it failed, its deadline ends it: %w", inst.id, err)
		}
		return instance{}, fmt.Errorf("namespace created instance %s without a command endpoint", inst.id)
	}
	if inst.id == "" {
		return instance{}, errors.New("namespace answered without an instance id")
	}
	return inst, nil
}

// a workspace at its limit of concurrent instances frees up as others end, but
// a machine over the largest the workspace allows never fits. namespace answers
// both with ResourceExhausted, told apart only by the message
var (
	errWorkspaceFull   = errors.New("the workspace is running as many instances as it allows")
	errMachineTooLarge = errors.New("the machine is larger than the workspace allows")
	// namespace turned the run's token down, as opposed to not being reachable
	errExchangeRejected = errors.New("namespace rejected the run's id token")
)

func classifyCreateError(err error) error {
	if status.Code(err) != codes.ResourceExhausted {
		return err
	}
	if strings.Contains(status.Convert(err).Message(), "more machine resources than workspace quota allows") {
		return fmt.Errorf("%w: %w", errMachineTooLarge, err)
	}
	return fmt.Errorf("%w: %w", errWorkspaceFull, err)
}

func (c *apiCloud) run(ctx context.Context, token string, inst instance, command []string, env map[string]string, cwd string, stdout, stderr io.Writer) (int32, error) {
	conn, err := c.conn(inst.commandEndpoint)
	if err != nil {
		return 0, err
	}
	vars := make([]*computepb.EnvironmentVariable, 0, len(env))
	for name, value := range env {
		vars = append(vars, &computepb.EnvironmentVariable{Name: name, Value: value})
	}
	req := &computepb.RunCommandRequest{
		InstanceId: inst.id,
		Command:    &computepb.Command{Command: command, EnvVars: vars, Cwd: cwd},
	}
	// with no container named, the command runs on the machine itself
	if inst.container {
		req.TargetContainerName = containerName
	}
	// the stream's context ends when run returns, rather than living on until
	// the workflow's does once the exit status has arrived
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	stream, err := computegrpc.NewCommandServiceClient(conn).RunCommand(bearer(ctx, token), req)
	if err != nil {
		return 0, err
	}
	for {
		resp, err := stream.Recv()
		if errors.Is(err, io.EOF) {
			return 0, errors.New("the command stream ended without an exit status")
		}
		if err != nil {
			return 0, err
		}
		if data := resp.GetData(); len(data) > 0 {
			out := stdout
			if resp.GetStream() == computepb.RunCommandResponse_STDERR {
				out = stderr
			}
			if _, err := out.Write(data); err != nil {
				return 0, err
			}
		}
		if status := resp.GetExitStatus(); status != nil {
			return status.GetExitCode(), nil
		}
	}
}

func (c *apiCloud) destroy(ctx context.Context, token, id string) error {
	conn, err := c.conn(c.computeEndpoint)
	if err != nil {
		return err
	}
	_, err = computegrpc.NewComputeServiceClient(conn).DestroyInstance(bearer(ctx, token), &computepb.DestroyInstanceRequest{
		InstanceId: id,
		Reason:     "spindle workflow finished",
	})
	return err
}

// one connection per endpoint for every run: the workspace token rides on
// each call, so runs in different workspaces can share it
func (c *apiCloud) conn(endpoint string) (*grpc.ClientConn, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if conn, ok := c.conns[endpoint]; ok {
		return conn, nil
	}
	u, err := url.Parse(endpoint)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" {
		return nil, fmt.Errorf("namespace endpoint %q isn't an https url", endpoint)
	}
	port := u.Port()
	if port == "" {
		port = "443"
	}
	conn, err := grpc.NewClient(net.JoinHostPort(u.Hostname(), port), grpc.WithTransportCredentials(credentials.NewTLS(&tls.Config{MinVersion: tls.VersionTLS12})))
	if err != nil {
		return nil, err
	}
	c.conns[endpoint] = conn
	return conn, nil
}

func bearer(ctx context.Context, token string) context.Context {
	return metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+token)
}
