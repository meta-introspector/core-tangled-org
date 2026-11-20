package nsapi_test

import (
	"bytes"
	"context"
	"errors"
	"slices"
	"strings"
	"testing"
	"time"

	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/engines/namespace/nsapi/nsapitest"
)

func signIn(t *testing.T, f *nsapitest.Fake, c *nsapi.Client) nsapi.Token {
	t.Helper()
	f.Set(func(f *nsapitest.Fake) { f.TrustedIDToken = "id-token" })
	tok, err := c.ExchangeOIDC(context.Background(), "tenant_abc", "id-token", time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	return tok
}

func TestExchangeSendsTheWorkspaceAndIdToken(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	if tok.IsZero() {
		t.Fatal("no token")
	}
	got := f.Exchanges()[0]
	if got.GetTenantId() != "tenant_abc" || got.GetOidcToken() != "id-token" || got.GetDuration().AsDuration() != time.Hour {
		t.Fatalf("exchanged %v", got)
	}
}

func TestExchangeStatusCodesMapToReasons(t *testing.T) {
	for code, want := range map[codes.Code]nsapi.ExchangeReason{
		codes.PermissionDenied: nsapi.ExchangeUntrusted,
		codes.Unauthenticated:  nsapi.ExchangeUntrusted,
		codes.NotFound:         nsapi.ExchangeWorkspaceNotFound,
		codes.InvalidArgument:  nsapi.ExchangeInvalid,
	} {
		f, c := nsapitest.Start(t)
		f.Set(func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(code, "no") })
		_, err := c.ExchangeOIDC(context.Background(), "tenant_abc", "id-token", time.Hour)
		var exchange *nsapi.ExchangeError
		if !errors.As(err, &exchange) || exchange.Reason != want {
			t.Errorf("%s: err = %v, want reason %d", code, err, want)
		}
	}
	f, c := nsapitest.Start(t)
	f.Set(func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(codes.Unavailable, "down") })
	_, err := c.ExchangeOIDC(context.Background(), "tenant_abc", "id-token", time.Hour)
	if errors.As(err, new(*nsapi.ExchangeError)) || status.Code(err) != codes.Unavailable {
		t.Fatalf("err = %v, want the outage as it is", err)
	}
}

func TestComputeCallsCarryTheWorkspaceToken(t *testing.T) {
	_, c := nsapitest.Start(t)
	err := c.Destroy(context.Background(), nsapi.NewToken("forged"), "inst1")
	if status.Code(err) != codes.Unauthenticated {
		t.Fatalf("err = %v, want a forged token refused", err)
	}
	if err := c.Destroy(context.Background(), nsapi.Token{}, "inst1"); err == nil {
		t.Fatal("destroyed without a token")
	}
}

func TestCreateSendsTheSpecAndReturnsTheInstance(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	deadline := time.Now().Add(time.Hour).Truncate(time.Second)
	inst, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{
		Shape:     nsapi.Shape{OS: nsapi.Linux, Arch: nsapi.AMD64, VCPU: 2, MemoryMiB: 4096},
		Selectors: []nsapi.Selector{{Name: "a", Value: "b"}},
		Container: &nsapi.ContainerSpec{Name: "job", Image: "alpine", Entrypoint: []string{"sleep", "infinity"}, Devices: []string{"/dev/kvm"}},
		Deadline:  deadline,
		Purpose:   "test",
	})
	if err != nil {
		t.Fatal(err)
	}
	if inst.ID != nsapitest.InstanceID || inst.URL != nsapitest.InstanceURL || inst.CommandEndpoint.String() != nsapitest.CommandEndpoint || !inst.Deadline.Equal(deadline) {
		t.Fatalf("instance = %+v", inst)
	}
	req := f.Creates()[0]
	shape := req.GetShape()
	if shape.GetOs() != "linux" || shape.GetMachineArch() != "amd64" || shape.GetVirtualCpu() != 2 || shape.GetMemoryMegabytes() != 4096 ||
		len(shape.GetSelectors()) != 1 || shape.GetSelectors()[0].GetName() != "a" || shape.GetSelectors()[0].GetValue() != "b" {
		t.Errorf("shape = %v", shape)
	}
	ct := req.GetContainers()
	if len(ct) != 1 || ct[0].GetName() != "job" || ct[0].GetImageRef() != "alpine" || !slices.Equal(ct[0].GetEntrypoint(), []string{"sleep", "infinity"}) ||
		!slices.Equal(ct[0].GetExperimental().GetDevices(), []string{"/dev/kvm"}) {
		t.Errorf("containers = %v", ct)
	}
	if req.GetDocumentedPurpose() != "test" || !req.GetDeadline().AsTime().Equal(deadline) {
		t.Errorf("purpose %q, deadline %v", req.GetDocumentedPurpose(), req.GetDeadline().AsTime())
	}
}

func TestAnInstanceWithoutACommandEndpointIsDestroyedAtOnce(t *testing.T) {
	for name, endpoint := range map[string]string{"none": "", "not https": "http://zrh.compute.namespace.test"} {
		f, c := nsapitest.Start(t)
		tok := signIn(t, f, c)
		f.Set(func(f *nsapitest.Fake) {
			f.CreateResponse = func(*computepb.CreateInstanceRequest) *computepb.DescribeInstanceResponse {
				return &computepb.DescribeInstanceResponse{
					Metadata:         &computepb.InstanceMetadata{InstanceId: "orphan"},
					ExtendedMetadata: &computepb.InstanceExtendedMetadata{CommandServiceEndpoint: endpoint},
				}
			}
		})
		_, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{Shape: nsapi.Shape{OS: nsapi.Linux, Arch: nsapi.AMD64, VCPU: 2, MemoryMiB: 4096}})
		if err == nil || !strings.Contains(err.Error(), "orphan") {
			t.Errorf("%s: err = %v, want the instance named", name, err)
		}
		if got := f.Destroys(); !slices.Equal(got, []string{"orphan"}) {
			t.Errorf("%s: destroyed %v, want the instance nothing could reach", name, got)
		}
	}
}

func TestAFailedDestroyOfAnUnreachableInstanceIsReported(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) {
		f.DestroyErr = status.Error(codes.Internal, "boom")
		f.CreateResponse = func(*computepb.CreateInstanceRequest) *computepb.DescribeInstanceResponse {
			return &computepb.DescribeInstanceResponse{Metadata: &computepb.InstanceMetadata{InstanceId: "orphan"}}
		}
	})
	_, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{})
	if err == nil || !strings.Contains(err.Error(), "Destroying the instance also failed") || !strings.Contains(err.Error(), "boom") {
		t.Fatalf("err = %v, want the failed destroy said", err)
	}
}

func TestCreateRefusalsDecodeTheirDetails(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	st, _ := status.New(codes.ResourceExhausted, "full").WithDetails(&computepb.ResourceLimitsError{
		Kind:      computepb.ResourceLimitsError_INSTANCE_COUNT_LIMIT,
		Requested: &computepb.ResourceLimitsError_Resource{InstanceCount: 1},
		Limits:    &computepb.ResourceLimitsError_Resource{InstanceCount: 4},
	})
	f.Set(func(f *nsapitest.Fake) { f.CreateErrs = []error{st.Err()} })
	_, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{})
	var capacity *nsapi.CapacityError
	if !errors.As(err, &capacity) || capacity.Kind != nsapi.CapacityInstanceCount || !capacity.Retryable() {
		t.Fatalf("err = %v, want a retryable instance count error", err)
	}
}

func TestRunStreamsOutputAndReturnsTheExitCode(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	inst, _ := c.Create(context.Background(), tok, nsapi.InstanceSpec{})
	f.Set(func(f *nsapitest.Fake) {
		f.Run = func(_ context.Context, _ *computepb.RunCommandRequest, send func(nsapitest.Output) error) (*int32, error) {
			send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDOUT, Data: "out"})
			send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDERR, Data: "err"})
			return nsapitest.Exit(3), nil
		}
	})
	var stdout, stderr bytes.Buffer
	code, err := c.Run(context.Background(), tok, inst, nsapi.Command{Args: []string{"bash", "-c", "x"}, Env: map[string]string{"A": "b"}, Cwd: "/w", Container: "job"}, &stdout, &stderr)
	if err != nil || code != 3 || stdout.String() != "out" || stderr.String() != "err" {
		t.Fatalf("code %d, err %v, stdout %q, stderr %q", code, err, stdout.String(), stderr.String())
	}
	req := f.Runs()[0]
	env := req.GetCommand().GetEnvVars()
	if req.GetInstanceId() != nsapitest.InstanceID || req.GetTargetContainerName() != "job" || req.GetCommand().GetCwd() != "/w" ||
		!slices.Equal(req.GetCommand().GetCommand(), []string{"bash", "-c", "x"}) || len(env) != 1 || env[0].GetName() != "A" || env[0].GetValue() != "b" {
		t.Fatalf("ran %v", req)
	}
}

func TestAStreamThatEndsWithoutAnExitStatusIsAnError(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	inst, _ := c.Create(context.Background(), tok, nsapi.InstanceSpec{})
	f.Set(func(f *nsapitest.Fake) {
		f.Run = func(context.Context, *computepb.RunCommandRequest, func(nsapitest.Output) error) (*int32, error) {
			return nil, nil
		}
	})
	_, err := c.Run(context.Background(), tok, inst, nsapi.Command{Args: []string{"true"}}, &bytes.Buffer{}, &bytes.Buffer{})
	if err == nil || !strings.Contains(err.Error(), "without an exit status") {
		t.Fatalf("err = %v, want the missing exit status said", err)
	}
}

func TestWaitReturnsWhenTheInstanceRuns(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) {
		f.WaitStatuses = []computepb.InstanceMetadata_Status{computepb.InstanceMetadata_CREATING, computepb.InstanceMetadata_RUNNING}
	})
	if err := c.Wait(context.Background(), tok, "inst1", "job"); err != nil {
		t.Fatal(err)
	}
}

func TestWaitOnAFailedInstanceSaysWhy(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) {
		f.WaitStatuses = []computepb.InstanceMetadata_Status{computepb.InstanceMetadata_CREATING, computepb.InstanceMetadata_ERROR}
		f.WaitErr = status.Error(codes.Internal, "creation failed")
		f.ShutdownReasons = []*computepb.DescribeInstanceResponse_ShutdownReason{{ContainerName: "job", ContainerFailedReason: "image pull failed", ErrorMessage: "manifest unknown"}}
	})
	err := c.Wait(context.Background(), tok, "inst1", "job")
	var failed *nsapi.InstanceFailedError
	if !errors.As(err, &failed) || len(failed.Reasons) != 1 || failed.Reasons[0].Container != "job" {
		t.Fatalf("err = %v, want the shutdown reasons", err)
	}
	if !strings.Contains(err.Error(), "image pull failed") || !strings.Contains(err.Error(), "manifest unknown") {
		t.Fatalf("err = %q, want the reason in it", err)
	}
}

func TestDescribeAndExtend(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	d, err := c.Describe(context.Background(), tok, "inst1")
	if err != nil || d.Status != nsapi.StatusRunning || d.Instance.ID != "inst1" || d.Instance.CommandEndpoint == nil {
		t.Fatalf("describe = %+v, %v", d, err)
	}
	if _, err := c.Extend(context.Background(), tok, "inst1", 15*time.Minute); err != nil {
		t.Fatal(err)
	}
	if ext := f.Extends(); len(ext) != 1 || ext[0].GetInstanceId() != "inst1" || ext[0].GetEnsureMinimum().AsDuration() != 15*time.Minute {
		t.Fatalf("extended %v", ext)
	}
}

func TestCreateRetriesOnlyWhatWasNeverSent(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) {
		f.CreateErrs = []error{status.Error(codes.Unavailable, "reset"), status.Error(codes.Unavailable, "reset")}
	})
	if _, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{}); err != nil || len(f.Creates()) != 3 {
		t.Fatalf("err = %v after %d creates, want two Unavailables retried", err, len(f.Creates()))
	}

	f, c = nsapitest.Start(t)
	tok = signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) { f.CreateErrs = []error{status.Error(codes.DeadlineExceeded, "slow")} })
	if _, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{}); status.Code(err) != codes.DeadlineExceeded || len(f.Creates()) != 1 {
		t.Fatalf("err = %v after %d creates, want a create that may have landed not repeated", err, len(f.Creates()))
	}
}

func TestRetriesGiveUpAfterTheirBudget(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) { f.DestroyErr = status.Error(codes.Unavailable, "down") })
	if err := c.Destroy(context.Background(), tok, "inst1"); status.Code(err) != codes.Unavailable || len(f.Destroys()) != 4 {
		t.Fatalf("err = %v after %d tries, want four tries then the outage", err, len(f.Destroys()))
	}
}

func TestAHungCallTimesOutOnItsOwn(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) { f.UnaryDelay = time.Hour })
	start := time.Now()
	_, err := c.Describe(context.Background(), tok, "inst1")
	if status.Code(err) != codes.DeadlineExceeded || time.Since(start) > 10*time.Second {
		t.Fatalf("err = %v after %v, want the call's own deadline", err, time.Since(start))
	}
}

func TestDestroyingAGoneInstanceIsSuccess(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	f.Set(func(f *nsapitest.Fake) { f.DestroyErr = status.Error(codes.NotFound, "gone") })
	if err := c.Destroy(context.Background(), tok, "inst1"); err != nil {
		t.Fatal(err)
	}
}

func TestRefusedCallsAreTypedPermissionErrors(t *testing.T) {
	f, c := nsapitest.Start(t)
	tok := signIn(t, f, c)
	inst, _ := c.Create(context.Background(), tok, nsapi.InstanceSpec{})
	f.Set(func(f *nsapitest.Fake) {
		f.Run = func(context.Context, *computepb.RunCommandRequest, func(nsapitest.Output) error) (*int32, error) {
			return nil, status.Error(codes.PermissionDenied, "no exec")
		}
		f.CreateErrs = []error{status.Error(codes.PermissionDenied, "no create")}
	})
	var permission *nsapi.PermissionError
	if _, err := c.Run(context.Background(), tok, inst, nsapi.Command{Args: []string{"true"}}, &bytes.Buffer{}, &bytes.Buffer{}); !errors.As(err, &permission) {
		t.Errorf("run err = %v, want a permission error", err)
	}
	if _, err := c.Create(context.Background(), tok, nsapi.InstanceSpec{}); !errors.As(err, &permission) {
		t.Errorf("create err = %v, want a permission error", err)
	}
}
