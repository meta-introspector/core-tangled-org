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
