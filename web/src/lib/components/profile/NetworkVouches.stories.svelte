<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NetworkVouches from "#lib/components/profile/NetworkVouches.svelte";
	import type { NetworkVouch } from "#lib/components/profile/types.ts";

	const vouch = (n: number): NetworkVouch => ({
		did: `did:plc:vouch00000000000000${n}`,
		handle: `voucher-${n}.tngl.sh`,
		kind: "vouch"
	});
	const denounce = (n: number): NetworkVouch => ({
		did: `did:plc:denounce0000000000${n}`,
		handle: `denouncer-${n}.tngl.sh`,
		kind: "denounce"
	});

	const { Story } = defineMeta({
		title: "Profile/NetworkVouches",
		component: NetworkVouches,
		tags: ["autodocs"],
		args: {
			subjectHandle: "erin.tngl.sh",
			vouches: [vouch(1), vouch(2), vouch(3)]
		}
	});
</script>

<!-- only vouches from the network -->
<Story name="Vouches only" />

<!-- only denouncements -->
<Story name="Denounces only" args={{ vouches: [denounce(1), denounce(2)] }} />

<!-- both rows, joined -->
<Story
	name="Mixed"
	args={{ vouches: [vouch(1), vouch(2), vouch(3), vouch(4), denounce(1), denounce(2)] }}
/>

<!-- more than fit: avatars collapse into +N -->
<Story name="Many vouches" args={{ vouches: Array.from({ length: 8 }, (_, i) => vouch(i + 1)) }} />

<!-- nothing to show: renders empty -->
<Story name="Empty" args={{ vouches: [] }} />
