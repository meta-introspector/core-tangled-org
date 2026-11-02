import type { NetworkVouch } from "#lib/components/profile/types.ts";

export const vouch = (n: number): NetworkVouch => ({
	did: `did:plc:vouch00000000000000${n}`,
	handle: `voucher-${n}.tngl.sh`,
	kind: "vouch"
});

export const manyVouches = Array.from({ length: 8 }, (_, i) => vouch(i + 1));
