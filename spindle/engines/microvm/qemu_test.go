//go:build linux

package microvm

import (
	"slices"
	"testing"
)

func TestQEMUArgsReportFreePages(t *testing.T) {
	for _, transport := range []string{"device", "pci"} {
		spec := validImageSpec()
		spec.RunnerConfig.VirtioTransport = transport
		args, err := qemuArgs(qemuArgsConfig{Image: spec, CID: minGuestCID})
		if err != nil {
			t.Fatal(err)
		}
		want := "virtio-balloon-" + transport + ",free-page-reporting=on"
		i := slices.Index(args, want)
		if i < 1 || args[i-1] != "-device" {
			t.Fatalf("qemu args for %s transport lack -device %s: %v", transport, want, args)
		}
	}
}

func TestQEMUReadOnlyToolsDisk(t *testing.T) {
	for _, transport := range []string{"device", "pci"} {
		t.Run(transport, func(t *testing.T) {
			spec := validImageSpec()
			spec.RunnerConfig.VirtioTransport = transport
			spec.Volumes = []Volume{{Image: "workspace", SizeMiB: 16384}}
			cfg := qemuArgsConfig{Image: spec, CID: minGuestCID, VolumePaths: map[string]string{"workspace": "/tmp/workspace.img"}}
			legacy, err := qemuArgs(cfg)
			if err != nil {
				t.Fatal(err)
			}
			cfg.Image.ToolsDisk = &ToolsDisk{Path: "/images/version-tools.squashfs", Identity: "version-tools.squashfs"}
			args, err := qemuArgs(cfg)
			if err != nil {
				t.Fatal(err)
			}
			want := []string{
				"id=store,format=raw,read-only=on,file=store-disk,if=none,aio=io_uring",
				"id=volume0,format=raw,read-only=off,file=/tmp/workspace.img,if=none,aio=io_uring,discard=unmap,cache=none",
				"id=tools,format=raw,read-only=on,file=/images/version-tools.squashfs,if=none,aio=io_uring",
			}
			if got := qemuOptValues(args, "-drive"); !slices.Equal(got, want) {
				t.Fatalf("drives = %v; want %v", got, want)
			}
			if got := qemuOptValues(legacy, "-drive"); !slices.Equal(got, want[:2]) {
				t.Fatalf("legacy drives = %v; want %v", got, want[:2])
			}
			previous := -1
			for _, drive := range []string{"store", "volume0", "tools,serial=spindle-tools"} {
				i := slices.Index(qemuOptValues(args, "-device"), "virtio-blk-"+transport+",drive="+drive)
				if i <= previous {
					t.Fatalf("missing or out-of-order virtio device %q: %v", drive, args)
				}
				previous = i
			}
			if got, want := resourcesForImage(cfg.Image), resourcesForImage(spec); got != want || got.DiskMiB != 16384 {
				t.Fatalf("resources with tools disk = %v; without = %v", got, want)
			}
		})
	}
}

func qemuOptValues(args []string, option string) []string {
	var values []string
	for i, arg := range args[:len(args)-1] {
		if arg == option {
			values = append(values, args[i+1])
		}
	}
	return values
}
