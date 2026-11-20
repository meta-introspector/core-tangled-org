package nsapi

import (
	"context"
	"errors"
	"fmt"
	"io"
	"time"

	computegrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/compute/v1beta/computev1betagrpc"
	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/stdlib"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/types/known/durationpb"
	"google.golang.org/protobuf/types/known/timestamppb"
)

const destroyTimeout = time.Minute

func (c *Client) computeClient(ctx context.Context, tok Token) (computegrpc.ComputeServiceClient, context.Context, error) {
	ctx, err := bearer(ctx, tok)
	if err != nil {
		return nil, nil, err
	}
	conn, err := c.conns.get(c.compute)
	if err != nil {
		return nil, nil, err
	}
	return computegrpc.NewComputeServiceClient(conn), ctx, nil
}

// Create starts an instance and returns before it is ready
//
// if namespace answers without what Run needs, Create destroys the instance
func (c *Client) Create(ctx context.Context, tok Token, spec InstanceSpec) (Instance, error) {
	compute, callCtx, err := c.computeClient(ctx, tok)
	if err != nil {
		return Instance{}, err
	}
	req := &computepb.CreateInstanceRequest{
		Shape: &computepb.InstanceShape{
			VirtualCpu:      spec.Shape.VCPU,
			MemoryMegabytes: spec.Shape.MemoryMiB,
			MachineArch:     spec.Shape.Arch.String(),
			Os:              spec.Shape.OS.String(),
		},
		DocumentedPurpose: spec.Purpose,
		Deadline:          timestamppb.New(spec.Deadline),
	}
	for _, s := range spec.Selectors {
		req.Shape.Selectors = append(req.Shape.Selectors, &stdlib.Label{Name: s.Name, Value: s.Value})
	}
	if ct := spec.Container; ct != nil {
		cr := &computepb.ContainerRequest{
			Name:       string(ct.Name),
			ImageRef:   ct.Image,
			Entrypoint: ct.Entrypoint,
		}
		if len(ct.Devices) > 0 {
			cr.Experimental = &computepb.ContainerRequest_ExperimentalFeatures{Devices: ct.Devices}
		}
		if ct.Job {
			cr.WorkloadType = computepb.ContainerRequest_JOB
		}
		cr.Volumes = volumeRequests(ct.Volumes)
		req.Containers = []*computepb.ContainerRequest{cr}
	}
	req.Volumes = volumeRequests(spec.Volumes)
	if ic := spec.ImageCache; ic != nil {
		req.ContainerCache = &computepb.ContainerCache{CacheVolumeTag: ic.Tag, SizeMb: ic.SizeMB}
	}
	var resp *computepb.DescribeInstanceResponse
	err = c.call(callCtx, unsent, func(ctx context.Context) (err error) {
		resp, err = compute.CreateInstance(ctx, req)
		return err
	})
	if err != nil {
		return Instance{}, createError(err)
	}
	inst, err := instanceOf(resp)
	if err == nil {
		return inst, nil
	}
	if inst.ID == "" {
		return Instance{}, err
	}
	destroyCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), destroyTimeout)
	defer cancel()
	if derr := c.Destroy(destroyCtx, tok, inst.ID); derr != nil {
		return Instance{}, fmt.Errorf("%w Destroying the instance also failed; its deadline will end it: %w", err, derr)
	}
	return Instance{}, err
}

func instanceOf(resp *computepb.DescribeInstanceResponse) (Instance, error) {
	inst := Instance{
		ID:       InstanceID(resp.GetMetadata().GetInstanceId()),
		URL:      resp.GetInstanceUrl(),
		Deadline: resp.GetMetadata().GetDeadline().AsTime(),
	}
	if inst.ID == "" {
		return inst, errors.New("Namespace answered without an instance ID.")
	}
	endpoint := resp.GetExtendedMetadata().GetCommandServiceEndpoint()
	if endpoint == "" {
		return inst, fmt.Errorf("Namespace created instance `%s` without a command endpoint.", inst.ID)
	}
	u, err := ParseEndpoint(endpoint)
	if err != nil {
		return inst, fmt.Errorf("Namespace created instance `%s` with a bad command endpoint: %w.", inst.ID, err)
	}
	inst.CommandEndpoint = u
	return inst, nil
}

// Wait returns when the instance, and its container if named, is ready
//
// an instance that fails gives an InstanceFailedError with its reasons
func (c *Client) Wait(ctx context.Context, tok Token, id InstanceID, container ContainerName) error {
	last, err := c.wait(ctx, tok, id, container)
	if status.Code(err) != codes.Internal && last != StatusError {
		return computeError(err)
	}
	d, derr := c.Describe(ctx, tok, id)
	if derr != nil {
		return fmt.Errorf("Instance `%s` failed, and describing it also failed: %w.", id, errors.Join(err, derr))
	}
	return &InstanceFailedError{ID: id, Reasons: d.ShutdownReasons}
}

func (c *Client) wait(ctx context.Context, tok Token, id InstanceID, container ContainerName) (Status, error) {
	compute, ctx, err := c.computeClient(ctx, tok)
	if err != nil {
		return StatusUnknown, err
	}
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	stream, err := compute.WaitInstance(ctx, &computepb.WaitInstanceRequest{InstanceId: string(id), ContainerName: string(container)})
	if err != nil {
		return StatusUnknown, err
	}
	last := StatusUnknown
	for {
		resp, err := stream.Recv()
		if errors.Is(err, io.EOF) {
			return last, nil
		}
		if err != nil {
			return last, err
		}
		if md := resp.GetMetadata(); md != nil {
			last = statusOf(md.GetStatus())
		}
	}
}

// Describe gives the status of an instance
func (c *Client) Describe(ctx context.Context, tok Token, id InstanceID) (Description, error) {
	compute, ctx, err := c.computeClient(ctx, tok)
	if err != nil {
		return Description{}, err
	}
	var resp *computepb.DescribeInstanceResponse
	err = c.call(ctx, idempotent, func(ctx context.Context) (err error) {
		resp, err = compute.DescribeInstance(ctx, &computepb.DescribeInstanceRequest{InstanceId: string(id)})
		return err
	})
	if err != nil {
		return Description{}, computeError(err)
	}
	inst, _ := instanceOf(resp)
	d := Description{Instance: inst, Status: statusOf(resp.GetMetadata().GetStatus())}
	for _, r := range resp.GetShutdownReasons() {
		d.ShutdownReasons = append(d.ShutdownReasons, ShutdownReason{
			ErrorCode:             r.GetErrorCode(),
			Message:               r.GetErrorMessage(),
			Container:             ContainerName(r.GetContainerName()),
			ContainerFailedReason: r.GetContainerFailedReason(),
		})
	}
	return d, nil
}

// Extend moves the deadline so the instance lives at least ensureMinimum more
func (c *Client) Extend(ctx context.Context, tok Token, id InstanceID, ensureMinimum time.Duration) (time.Time, error) {
	compute, ctx, err := c.computeClient(ctx, tok)
	if err != nil {
		return time.Time{}, err
	}
	var resp *computepb.ExtendInstanceResponse
	err = c.call(ctx, idempotent, func(ctx context.Context) (err error) {
		resp, err = compute.ExtendInstance(ctx, &computepb.ExtendInstanceRequest{
			InstanceId:    string(id),
			EnsureMinimum: durationpb.New(ensureMinimum),
		})
		return err
	})
	if err != nil {
		return time.Time{}, computeError(err)
	}
	return resp.GetNewDeadline().AsTime(), nil
}

// Destroy ends an instance, an instance that is already gone is not an error
func (c *Client) Destroy(ctx context.Context, tok Token, id InstanceID) error {
	compute, ctx, err := c.computeClient(ctx, tok)
	if err != nil {
		return err
	}
	err = c.call(ctx, idempotent, func(ctx context.Context) error {
		_, err := compute.DestroyInstance(ctx, &computepb.DestroyInstanceRequest{
			InstanceId: string(id),
			Reason:     "spindle workflow finished",
		})
		return err
	})
	if status.Code(err) == codes.NotFound {
		return nil
	}
	return computeError(err)
}

func volumeRequests(vs []VolumeSpec) []*computepb.VolumeRequest {
	var reqs []*computepb.VolumeRequest
	for _, v := range vs {
		reqs = append(reqs, &computepb.VolumeRequest{
			MountPoint:      v.MountPoint,
			Tag:             v.Tag,
			SizeMb:          v.SizeMB,
			PersistencyKind: computepb.VolumeRequest_CACHE,
		})
	}
	return reqs
}

func statusOf(s computepb.InstanceMetadata_Status) Status {
	switch s {
	case computepb.InstanceMetadata_PENDING:
		return StatusPending
	case computepb.InstanceMetadata_CREATING:
		return StatusCreating
	case computepb.InstanceMetadata_RUNNING:
		return StatusRunning
	case computepb.InstanceMetadata_DESTROYED:
		return StatusDestroyed
	case computepb.InstanceMetadata_DESTROYING:
		return StatusDestroying
	case computepb.InstanceMetadata_SUSPENDING:
		return StatusSuspending
	case computepb.InstanceMetadata_SUSPENDED:
		return StatusSuspended
	case computepb.InstanceMetadata_ERROR:
		return StatusError
	}
	return StatusUnknown
}
