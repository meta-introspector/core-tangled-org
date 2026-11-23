package namespace

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"tangled.org/core/spindle/engines/namespace/nsapi/nsapitest"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

const cachedManifest = `engine: namespace
namespace:
  workspace: tenant_abc
  machine: linux/arm64:4x8
image: ghcr.io/example/ci:1
cache:
  - key: go
    hash: [go.sum]
    fallback: true
    paths: [.gocache]
steps:
  - name: test
    command: go test ./...
`

func lastExit(ns *nsapitest.Fake) string {
	runs := ns.Runs()
	args := runs[len(runs)-1].GetCommand().GetCommand()
	return args[len(args)-1]
}

func TestCacheEntriesGetAVolumeThatTheJobContainerKeepsWhenTheRunSucceeds(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.DescribeStatus = computepb.InstanceMetadata_DESTROYED })
	wf := initWorkflow(t, e, cachedManifest)
	if err := runAll(t, e, wf); err != nil {
		t.Fatal(err)
	}
	ct := ns.Creates()[0].GetContainers()[0]
	vols := ct.GetVolumes()
	if len(vols) != 1 || vols[0].GetMountPoint() != "/tangled/cache" || vols[0].GetTag() != "tangled/did-plc-repo/ci/linux-arm64/paths" ||
		vols[0].GetSizeMb() != defaultCacheSizeGB*1024 || vols[0].GetPersistencyKind() != computepb.VolumeRequest_CACHE {
		t.Fatalf("volumes = %v, want one cache volume for the repo's workflow at /tangled/cache", vols)
	}
	if ct.GetWorkloadType() != computepb.ContainerRequest_JOB || !slices.Equal(ct.GetEntrypoint(), jobEntrypoint()) {
		t.Fatalf("container = %v, want a job that waits to be told how to exit", ct)
	}

	var names []string
	for _, s := range wf.Steps {
		names = append(names, s.Name())
	}
	if restore := slices.Index(names, "Restore caches"); restore < 1 || restore > userSteps(wf)[0] {
		t.Fatalf("steps %q, want the caches restored after the checkout and before the user's steps", names)
	}

	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatal(err)
	}
	if got := lastExit(ns); !strings.Contains(got, "echo 0 > "+exitFile) {
		t.Errorf("ended the job with %q, want exit 0 so namespace keeps the cache", got)
	}
	if d := ns.Destroys(); len(d) != 0 {
		t.Errorf("destroyed %v, want the stopped job left to namespace", d)
	}
}

func TestAFailedRunDiscardsTheCacheUnlessEveryEntrySavesAlways(t *testing.T) {
	for _, tc := range []struct {
		when, want string
	}{
		{"on-success", "echo 1 > "},
		{"always", "echo 0 > "},
	} {
		e, ns := newTestEngine(t, func(f *nsapitest.Fake) {
			f.DescribeStatus = computepb.InstanceMetadata_DESTROYED
			f.Run = steps(nil, map[string]int32{"go test ./...": 1})
		})
		wf := initWorkflow(t, e, strings.Replace(cachedManifest, "fallback: true", "fallback: true\n    when: "+tc.when, 1))
		if err := runAll(t, e, wf); err == nil {
			t.Fatal("the failing step passed")
		}
		if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
			t.Fatal(err)
		}
		if got := lastExit(ns); !strings.Contains(got, tc.want+exitFile) {
			t.Errorf("when: %s ended the failed job with %q, want %q", tc.when, got, tc.want)
		}
	}
}

func TestACanceledRunDiscardsTheCache(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.DescribeStatus = computepb.InstanceMetadata_DESTROYED })
	wf := initWorkflow(t, e, strings.Replace(cachedManifest, "fallback: true", "fallback: true\n    when: always", 1))
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	e.RunStep(ctx, wid, wf, 0, nil, logs)
	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatal(err)
	}
	if got := lastExit(ns); !strings.Contains(got, "echo 1 > "+exitFile) {
		t.Errorf("ended the canceled job with %q, want exit 1", got)
	}
}

func TestAJobThatDoesntStopIsDestroyed(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	e.jobExitTimeout = 10 * time.Millisecond
	wf := initWorkflow(t, e, cachedManifest)
	if err := runAll(t, e, wf); err != nil {
		t.Fatal(err)
	}
	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatal(err)
	}
	if d := ns.Destroys(); !slices.Equal(d, []string{nsapitest.InstanceID}) {
		t.Fatalf("destroyed %v, want the instance once its job didn't stop", d)
	}
}

func TestAWorkflowWithoutCachesKeepsAPlainContainer(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, manifest)
	if err := runAll(t, e, wf); err != nil {
		t.Fatal(err)
	}
	ct := ns.Creates()[0].GetContainers()[0]
	if len(ct.GetVolumes()) != 0 || ct.GetWorkloadType() == computepb.ContainerRequest_JOB || !slices.Equal(ct.GetEntrypoint(), []string{"sleep", "infinity"}) {
		t.Fatalf("container = %v, want sleep infinity and no volumes", ct)
	}
	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatal(err)
	}
	if d := ns.Destroys(); len(d) != 1 {
		t.Fatalf("destroyed %v, want the instance", d)
	}
}

func TestTheNixAndImageCachesOnLinux(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, `engine: namespace
namespace:
  workspace: tenant_abc
  machine: linux/amd64:4x8
  cache: {size: 50, nix: true, images: true}
image: docker.io/library/buildpack-deps:trixie
steps:
  - name: build
    command: nix build
`)
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatal(err)
	}
	req := ns.Creates()[0]
	vols := req.GetContainers()[0].GetVolumes()
	if len(vols) != 1 || vols[0].GetMountPoint() != "/nix" || vols[0].GetTag() != "tangled/did-plc-repo/ci/linux-amd64/nix" || vols[0].GetSizeMb() != 50*1024 {
		t.Errorf("volumes = %v, want /nix on a 50 GB cache volume", vols)
	}
	if cc := req.GetContainerCache(); cc.GetCacheVolumeTag() != "tangled/did-plc-repo/images/amd64" || cc.GetSizeMb() != 50*1024 {
		t.Errorf("container cache = %v, want the repo's image cache", cc)
	}
	install := slices.IndexFunc(wf.Steps, func(s models.Step) bool { return s.Name() == "Install Nix" })
	if install < 0 || !wf.Steps[install].(Step).root || !strings.Contains(wf.Steps[install].Command(), "--prefer-upstream-nix") {
		t.Fatalf("steps = %v, want upstream nix installed as root", wf.Steps)
	}
}

func TestCachingRefusals(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	for raw, want := range map[string]string{
		"namespace: {workspace: t, cache: {nix: true}}":                                  "needs an `image` without Nix",
		"namespace: {workspace: t, cache: {nix: true}}\nimage: docker.io/nixos/nix:2.24": "can't be used with",
		"namespace: {workspace: t, machine: macos/arm64:6x14, cache: {images: true}}":    "`namespace.cache.images` is not supported",
		"namespace: {workspace: t, cache: {size: -1}}":                                   "has to be positive",
		"namespace: {workspace: t}\ncache: [{key: 'bad key', paths: [x]}]":               "invalid key",
		"namespace: {workspace: t}\ncache: [{key: go, paths: [x], when: sometimes}]":     "when",
	} {
		_, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: "engine: namespace\n" + raw + "\nsteps: [{name: a, command: 'true'}]\n"}, trigger)
		if err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: err = %v, want %q", raw, err, want)
		}
	}
}

func TestAMacPutsItsCachesOnTheMachineAndNixOnAnUnencryptedVolume(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, `engine: namespace
namespace:
  workspace: tenant_abc
  machine: macos/arm64:6x14
  cache: {nix: true}
cache:
  - key: deps
    paths: [.build]
steps:
  - name: test
    command: swift test
`)
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatal(err)
	}
	var mounts []string
	for _, v := range ns.Creates()[0].GetVolumes() {
		mounts = append(mounts, v.GetMountPoint())
	}
	if !slices.Equal(mounts, []string{"/Volumes/tangled-cache", "/Volumes/tangled-nix"}) {
		t.Errorf("mounted %q, want the paths and nix volumes on the machine", mounts)
	}
	install := slices.IndexFunc(wf.Steps, func(s models.Step) bool { return s.Name() == "Install Nix" })
	if st := wf.Steps[install].(Step); st.environment["TANGLED_NIX_VOLUME"] != "/Volumes/tangled-nix" || !strings.Contains(st.command, "--encrypt false") {
		t.Errorf("installs nix with %v, want upstream nix on the unencrypted nix volume another mac can open", st)
	}
}

func TestTheRestoreStepLinksPathsIntoTheVolumeAndFallsBack(t *testing.T) {
	if _, err := exec.LookPath("bash"); err != nil {
		t.Skip("no bash")
	}
	vol := t.TempDir()
	entries := []models.CacheEntry{
		{Key: "go", Hash: []string{"go.sum"}, Fallback: true, Paths: []string{".gocache"}},
		{Key: "strict", Hash: []string{"go.sum"}, Paths: []string{"out"}},
	}
	script := restoreStep(entries, vol).Command()
	checkout := func(sum string) string {
		dir := t.TempDir()
		os.WriteFile(filepath.Join(dir, "go.sum"), []byte(sum), 0o644)
		cmd := exec.Command("bash", "-c", script)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "TANGLED_CACHE="+vol)
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("restore: %v\n%s", err, out)
		}
		return dir
	}

	first := checkout("v1")
	if dest, err := os.Readlink(filepath.Join(first, ".gocache")); err != nil || !strings.HasPrefix(dest, vol) {
		t.Fatalf(".gocache -> %q (%v), want a link into the volume", dest, err)
	}
	os.WriteFile(filepath.Join(first, ".gocache", "built"), []byte("x"), 0o644)
	os.WriteFile(filepath.Join(first, "out", "built"), []byte("x"), 0o644)
	os.Chmod(filepath.Join(first, "out"), 0o555)

	again := checkout("v1")
	if _, err := os.Stat(filepath.Join(again, ".gocache", "built")); err != nil {
		t.Errorf("a second run with the same hash lost the cache: %v", err)
	}

	bumped := checkout("v2")
	if _, err := os.Stat(filepath.Join(bumped, ".gocache", "built")); err != nil {
		t.Errorf("fallback: true didn't carry the cache to the new hash: %v", err)
	}
	if _, err := os.Stat(filepath.Join(bumped, "out", "built")); err == nil {
		t.Error("an entry without fallback kept the old hash's files")
	}
	if dirs, _ := os.ReadDir(filepath.Join(vol, "go")); len(dirs) != 1 {
		t.Errorf("the volume keeps %d hashes of go, want only the current one", len(dirs))
	}
}
