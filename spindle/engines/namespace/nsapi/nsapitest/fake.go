package nsapitest

import (
	"context"
	"fmt"
	"net"
	"strings"
	"sync"
	"testing"
	"time"

	computegrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/compute/v1beta/computev1betagrpc"
	iamgrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/iam/v1beta/iamv1betagrpc"
	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	iampb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/iam/v1beta"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/resolver"
	"google.golang.org/grpc/status"
	"google.golang.org/grpc/test/bufconn"
	"google.golang.org/protobuf/types/known/emptypb"
	"google.golang.org/protobuf/types/known/timestamppb"
	"tangled.org/core/spindle/engines/namespace/nsapi"
)

const (
	IAMEndpoint     = "https://iam.namespace.test"
	ComputeEndpoint = "https://us.compute.namespace.test"
	CommandEndpoint = "https://zrh.compute.namespace.test"
	InstanceID      = "inst1"
	InstanceURL     = "https://cloud.namespace.so/inst1"
)

type Output struct {
	Stream computepb.RunCommandResponse_Stream
	Data   string
}

type RunFunc func(ctx context.Context, req *computepb.RunCommandRequest, send func(Output) error) (exit *int32, err error)

type Fake struct {
	iamgrpc.UnimplementedTokenServiceServer
	computegrpc.UnimplementedComputeServiceServer
	computegrpc.UnimplementedCommandServiceServer

	mu sync.Mutex

	TrustedIDToken  string
	ExchangeErr     error
	ExchangeErrs    []error
	UnaryDelay      time.Duration
	CreateErrs      []error
	OnCreate        func(count int)
	CreateResponse  func(*computepb.CreateInstanceRequest) *computepb.DescribeInstanceResponse
	Run             RunFunc
	WaitStatuses    []computepb.InstanceMetadata_Status
	WaitErr         error
	ShutdownReasons []*computepb.DescribeInstanceResponse_ShutdownReason
	DescribeStatus  computepb.InstanceMetadata_Status
	DestroyErr      error
	DestroyErrs     []error

	tokens    map[string]bool
	exchanges []*iampb.IssueTenantTokenWithOIDCRequest
	creates   []*computepb.CreateInstanceRequest
	runs      []*computepb.RunCommandRequest
	extends   []*computepb.ExtendInstanceRequest
	destroys  []string
}

func Exit(code int32) *int32 { return &code }

func Start(t testing.TB) (*Fake, *nsapi.Client) {
	t.Helper()
	f := &Fake{tokens: map[string]bool{}}
	lis := bufconn.Listen(1 << 20)
	srv := grpc.NewServer()
	iamgrpc.RegisterTokenServiceServer(srv, f)
	computegrpc.RegisterComputeServiceServer(srv, f)
	computegrpc.RegisterCommandServiceServer(srv, f)
	go srv.Serve(lis)
	t.Cleanup(srv.Stop)

	iam, err := nsapi.ParseEndpoint(IAMEndpoint)
	if err != nil {
		t.Fatal(err)
	}
	compute, err := nsapi.ParseEndpoint(ComputeEndpoint)
	if err != nil {
		t.Fatal(err)
	}
	client := nsapi.NewClient(iam, compute,
		nsapi.WithDialOptions(
			grpc.WithTransportCredentials(insecure.NewCredentials()),
			grpc.WithResolvers(anyHost{}),
			grpc.WithContextDialer(func(ctx context.Context, _ string) (net.Conn, error) { return lis.DialContext(ctx) }),
		),
		nsapi.WithRetry(time.Millisecond, 4),
		nsapi.WithCallTimeout(time.Second),
	)
	t.Cleanup(func() { client.Close() })
	return f, client
}

type anyHost struct{}

func (anyHost) Scheme() string { return "dns" }

func (anyHost) Build(target resolver.Target, cc resolver.ClientConn, _ resolver.BuildOptions) (resolver.Resolver, error) {
	err := cc.UpdateState(resolver.State{Addresses: []resolver.Address{{Addr: target.Endpoint()}}})
	return anyHost{}, err
}

func (anyHost) ResolveNow(resolver.ResolveNowOptions) {}
func (anyHost) Close()                                {}

func (f *Fake) Exchanges() []*iampb.IssueTenantTokenWithOIDCRequest {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]*iampb.IssueTenantTokenWithOIDCRequest(nil), f.exchanges...)
}

func (f *Fake) Creates() []*computepb.CreateInstanceRequest {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]*computepb.CreateInstanceRequest(nil), f.creates...)
}

func (f *Fake) Runs() []*computepb.RunCommandRequest {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]*computepb.RunCommandRequest(nil), f.runs...)
}

func (f *Fake) Extends() []*computepb.ExtendInstanceRequest {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]*computepb.ExtendInstanceRequest(nil), f.extends...)
}

func (f *Fake) Destroys() []string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]string(nil), f.destroys...)
}

func (f *Fake) Set(fn func(*Fake)) {
	f.mu.Lock()
	defer f.mu.Unlock()
	fn(f)
}

func (f *Fake) authorize(ctx context.Context) error {
	md, _ := metadata.FromIncomingContext(ctx)
	for _, v := range md.Get("authorization") {
		if tok, ok := strings.CutPrefix(v, "Bearer "); ok && f.tokens[tok] {
			return nil
		}
	}
	return status.Error(codes.Unauthenticated, "no valid workspace token")
}

func (f *Fake) delay(ctx context.Context) error {
	f.mu.Lock()
	d := f.UnaryDelay
	f.mu.Unlock()
	if d == 0 {
		return nil
	}
	select {
	case <-ctx.Done():
		return status.FromContextError(ctx.Err()).Err()
	case <-time.After(d):
		return nil
	}
}

func (f *Fake) IssueTenantTokenWithOIDC(ctx context.Context, req *iampb.IssueTenantTokenWithOIDCRequest) (*iampb.IssueTenantTokenResponse, error) {
	if err := f.delay(ctx); err != nil {
		return nil, err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	f.exchanges = append(f.exchanges, req)
	if len(f.ExchangeErrs) > 0 {
		err := f.ExchangeErrs[0]
		f.ExchangeErrs = f.ExchangeErrs[1:]
		return nil, err
	}
	if f.ExchangeErr != nil {
		return nil, f.ExchangeErr
	}
	if req.GetOidcToken() != f.TrustedIDToken {
		return nil, status.Error(codes.PermissionDenied, "no trust relationship matched")
	}
	tok := fmt.Sprintf("ws-token-%d", len(f.exchanges))
	f.tokens[tok] = true
	return &iampb.IssueTenantTokenResponse{BearerToken: tok}, nil
}

func (f *Fake) CreateInstance(ctx context.Context, req *computepb.CreateInstanceRequest) (*computepb.DescribeInstanceResponse, error) {
	if err := f.delay(ctx); err != nil {
		return nil, err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.authorize(ctx); err != nil {
		return nil, err
	}
	f.creates = append(f.creates, req)
	if f.OnCreate != nil {
		f.OnCreate(len(f.creates))
	}
	if len(f.CreateErrs) > 0 {
		err := f.CreateErrs[0]
		f.CreateErrs = f.CreateErrs[1:]
		return nil, err
	}
	if f.CreateResponse != nil {
		return f.CreateResponse(req), nil
	}
	return &computepb.DescribeInstanceResponse{
		InstanceUrl:      InstanceURL,
		Metadata:         &computepb.InstanceMetadata{InstanceId: InstanceID, Deadline: req.GetDeadline(), Status: computepb.InstanceMetadata_CREATING},
		ExtendedMetadata: &computepb.InstanceExtendedMetadata{CommandServiceEndpoint: CommandEndpoint},
	}, nil
}

func (f *Fake) WaitInstance(req *computepb.WaitInstanceRequest, stream grpc.ServerStreamingServer[computepb.WaitInstanceResponse]) error {
	f.mu.Lock()
	statuses, waitErr, err := f.WaitStatuses, f.WaitErr, f.authorize(stream.Context())
	f.mu.Unlock()
	if err != nil {
		return err
	}
	for _, s := range statuses {
		if err := stream.Send(&computepb.WaitInstanceResponse{Metadata: &computepb.InstanceMetadata{InstanceId: req.GetInstanceId(), Status: s}}); err != nil {
			return err
		}
	}
	return waitErr
}

func (f *Fake) DescribeInstance(ctx context.Context, req *computepb.DescribeInstanceRequest) (*computepb.DescribeInstanceResponse, error) {
	if err := f.delay(ctx); err != nil {
		return nil, err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.authorize(ctx); err != nil {
		return nil, err
	}
	st := computepb.InstanceMetadata_RUNNING
	if len(f.ShutdownReasons) > 0 {
		st = computepb.InstanceMetadata_ERROR
	}
	if f.DescribeStatus != 0 {
		st = f.DescribeStatus
	}
	return &computepb.DescribeInstanceResponse{
		InstanceUrl:      InstanceURL,
		Metadata:         &computepb.InstanceMetadata{InstanceId: req.GetInstanceId(), Status: st},
		ExtendedMetadata: &computepb.InstanceExtendedMetadata{CommandServiceEndpoint: CommandEndpoint},
		ShutdownReasons:  f.ShutdownReasons,
	}, nil
}

func (f *Fake) ExtendInstance(ctx context.Context, req *computepb.ExtendInstanceRequest) (*computepb.ExtendInstanceResponse, error) {
	if err := f.delay(ctx); err != nil {
		return nil, err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.authorize(ctx); err != nil {
		return nil, err
	}
	f.extends = append(f.extends, req)
	return &computepb.ExtendInstanceResponse{NewDeadline: timestamppb.Now()}, nil
}

func (f *Fake) DestroyInstance(ctx context.Context, req *computepb.DestroyInstanceRequest) (*emptypb.Empty, error) {
	if err := f.delay(ctx); err != nil {
		return nil, err
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.authorize(ctx); err != nil {
		return nil, err
	}
	f.destroys = append(f.destroys, req.GetInstanceId())
	if len(f.DestroyErrs) > 0 {
		err := f.DestroyErrs[0]
		f.DestroyErrs = f.DestroyErrs[1:]
		return nil, err
	}
	if f.DestroyErr != nil {
		return nil, f.DestroyErr
	}
	return &emptypb.Empty{}, nil
}

func (f *Fake) RunCommand(req *computepb.RunCommandRequest, stream grpc.ServerStreamingServer[computepb.RunCommandResponse]) error {
	f.mu.Lock()
	if err := f.authorize(stream.Context()); err != nil {
		f.mu.Unlock()
		return err
	}
	f.runs = append(f.runs, req)
	run := f.Run
	f.mu.Unlock()
	exit := Exit(0)
	if run != nil {
		var err error
		exit, err = run(stream.Context(), req, func(o Output) error {
			return stream.Send(&computepb.RunCommandResponse{Stream: o.Stream, Data: []byte(o.Data)})
		})
		if err != nil {
			return err
		}
	}
	if exit == nil {
		return nil
	}
	return stream.Send(&computepb.RunCommandResponse{ExitStatus: &computepb.RunCommandResponse_ExitStatus{ExitCode: *exit}})
}
