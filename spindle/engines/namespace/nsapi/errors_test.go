package nsapi

import (
	"errors"
	"testing"

	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/protoadapt"
)

func withDetails(t *testing.T, code codes.Code, msg string, details ...protoadapt.MessageV1) error {
	t.Helper()
	st, err := status.New(code, msg).WithDetails(details...)
	if err != nil {
		t.Fatal(err)
	}
	return st.Err()
}

func resource(vcpu, mem, count int32) *computepb.ResourceLimitsError_Resource {
	return &computepb.ResourceLimitsError_Resource{VirtualCpu: vcpu, MemoryMegabytes: mem, InstanceCount: count}
}

func TestCreateErrorsDecodeTheirDetails(t *testing.T) {
	full := withDetails(t, codes.ResourceExhausted, "full", &computepb.ResourceLimitsError{
		Kind: computepb.ResourceLimitsError_CPU_MEMORY_LIMIT, Requested: resource(4, 8192, 0), Used: resource(30, 60000, 0), Limits: resource(32, 65536, 0),
	})
	var capacity *CapacityError
	if err := createError(full); !errors.As(err, &capacity) || capacity.Kind != CapacityCPUMemory || !capacity.Retryable() ||
		capacity.Requested != (Resources{VCPU: 4, MemoryMiB: 8192}) || capacity.Limit != (Resources{VCPU: 32, MemoryMiB: 65536}) {
		t.Fatalf("createError(full) = %#v, want a retryable cpu/memory capacity error", err)
	}
	if status.Code(errors.Unwrap(capacity)) != codes.ResourceExhausted {
		t.Fatal("the capacity error lost the status it came from")
	}

	tooLarge := withDetails(t, codes.ResourceExhausted, "too large", &computepb.ResourceLimitsError{
		Kind: computepb.ResourceLimitsError_CPU_MEMORY_LIMIT, Requested: resource(64, 8192, 0), Limits: resource(32, 65536, 0),
	})
	if err := createError(tooLarge); !errors.As(err, &capacity) || capacity.Retryable() {
		t.Fatalf("createError(tooLarge) = %v, want a capacity error that never clears", err)
	}

	count := withDetails(t, codes.ResourceExhausted, "count", &computepb.ResourceLimitsError{
		Kind: computepb.ResourceLimitsError_INSTANCE_COUNT_LIMIT, Requested: resource(0, 0, 1), Used: resource(0, 0, 5), Limits: resource(0, 0, 5),
	})
	if err := createError(count); !errors.As(err, &capacity) || capacity.Kind != CapacityInstanceCount || !capacity.Retryable() {
		t.Fatalf("createError(count) = %v, want a retryable instance count error", err)
	}

	var usage *UsageLimitError
	if err := createError(withDetails(t, codes.ResourceExhausted, "usage", &computepb.UsageLimitsError{
		Used: &computepb.UsageLimitsError_Usage{ComputeUnitMinutes: 10}, Limits: &computepb.UsageLimitsError_Usage{ComputeUnitMinutes: 10},
	})); !errors.As(err, &usage) || usage.UsedComputeUnitMinutes != 10 {
		t.Fatalf("got %v, want a usage limit error", err)
	}

	var platform *PlatformNotAllowedError
	if err := createError(withDetails(t, codes.FailedPrecondition, "platform", &computepb.PlatformNotAllowedError{
		RequestedPlatform: "macos/arm64", AllowedPlatforms: []string{"linux/amd64"},
	})); !errors.As(err, &platform) || platform.Requested != "macos/arm64" {
		t.Fatalf("got %v, want a platform error", err)
	}

	var region *NoRegionError
	if err := createError(withDetails(t, codes.Unavailable, "region", &computepb.NoEligibleRegionError{RequestedPlatform: "macos/arm64"})); !errors.As(err, &region) {
		t.Fatalf("got %v, want a region error", err)
	}
}

func TestAnUnrecognisedExhaustionIsNeverRetried(t *testing.T) {
	var capacity *CapacityError
	err := createError(status.Error(codes.ResourceExhausted, "more machine resources than workspace quota allows"))
	if !errors.As(err, &capacity) || capacity.Kind != CapacityUnknown || capacity.Retryable() {
		t.Fatalf("got %v, want a capacity error that isn't retried", err)
	}
	if capacity.Said() != "more machine resources than workspace quota allows." {
		t.Fatalf("err = %q, want namespace's message", err)
	}
}

func TestOtherCreateErrorsPassThrough(t *testing.T) {
	in := status.Error(codes.InvalidArgument, "bad image")
	if err := createError(in); err != in {
		t.Fatalf("got %v, want the status untouched", err)
	}
}

func TestExchangeErrorsSayWhy(t *testing.T) {
	for code, want := range map[codes.Code]ExchangeReason{
		codes.Unauthenticated:    ExchangeUntrusted,
		codes.PermissionDenied:   ExchangeUntrusted,
		codes.NotFound:           ExchangeWorkspaceNotFound,
		codes.InvalidArgument:    ExchangeInvalid,
		codes.FailedPrecondition: ExchangeInvalid,
	} {
		var exchange *ExchangeError
		if err := exchangeError(status.Error(code, "no")); !errors.As(err, &exchange) || exchange.Reason != want {
			t.Errorf("%s: got %v, want reason %d", code, err, want)
		}
	}
	if err := exchangeError(status.Error(codes.Unavailable, "down")); errors.As(err, new(*ExchangeError)) {
		t.Errorf("an outage became an exchange refusal: %v", err)
	}
}

func TestSaidDropsTheRPCPrefixesNamespaceNests(t *testing.T) {
	err := status.Error(codes.NotFound, "rpc error: code = NotFound desc = image not found")
	if got := Said(err); got != "image not found." {
		t.Fatalf("Said = %q", got)
	}
}

func TestAShapeNamespaceDoesntSellListsWhatItDoes(t *testing.T) {
	var shape *ShapeNotOfferedError
	err := createError(status.Error(codes.InvalidArgument, "invalid cpu/mem 3/7 expected in range ([1 2 4] / [2 4 8 16])"))
	if !errors.As(err, &shape) || len(shape.VCPUs) != 3 || len(shape.MemoryGB) != 4 {
		t.Fatalf("got %#v, want linux's two lists", err)
	}
	err = createError(status.Error(codes.InvalidArgument, "invalid cpu/mem 4/8 expected one of 4x7, 4x14, 6x14"))
	if !errors.As(err, &shape) || len(shape.Sizes) != 3 || shape.Sizes[1] != "4x14" {
		t.Fatalf("got %#v, want macos's sizes", err)
	}
}

func TestImageAndBaseImageFailuresAreTyped(t *testing.T) {
	var pull *ImagePullError
	if err := createError(status.Error(codes.Internal, "rpc error: code = Internal desc = failed to create instance: failed to resolve image docker.io/x:y")); !errors.As(err, &pull) {
		t.Fatalf("got %v, want an image pull error", err)
	}
	var base *BaseImageNotFoundError
	if err := createError(status.Error(codes.NotFound, "image not found for tenant_id=t macos_version=10.x")); !errors.As(err, &base) {
		t.Fatalf("got %v, want a base image error", err)
	}
}
