package quota_test

import (
	"testing"

	"tangled.org/core/spindle/quota"
)

func TestValidateNixObject(t *testing.T) {
	valid := func() quota.ReserveRequest {
		return quota.ReserveRequest{
			Kind:      quota.KindNixCache,
			Key:       quota.NixCacheKey("cache", "abc"),
			Identity:  quota.Identity{OwnerDID: "did:web:o", RepoDID: "did:web:r"},
			Resources: quota.Resources{quota.ResourceCacheStorageBytes: 10},
			NixObject: &quota.NixObject{Cache: "cache", StoreHash: "abc", StorePath: "/nix/store/abc-x", NarSize: 10},
		}
	}
	if err := quota.Validate(valid()); err != nil {
		t.Fatalf("valid request: %v", err)
	}

	for name, mutate := range map[string]func(*quota.ReserveRequest){
		"wrong kind":    func(r *quota.ReserveRequest) { r.Kind = quota.KindGenericCache },
		"key mismatch":  func(r *quota.ReserveRequest) { r.Key = "cache/other" },
		"size mismatch": func(r *quota.ReserveRequest) { r.NixObject.NarSize = 11 },
		"too many refs": func(r *quota.ReserveRequest) { r.NixObject.References = make([]string, quota.MaxNixReferences+1) },
	} {
		req := valid()
		mutate(&req)
		if err := quota.Validate(req); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
}
