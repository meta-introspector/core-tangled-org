<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RepoForkForm from "$lib/components/repo/RepoForkForm.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";

	const repo: RepoInfo = {
		uri: "at://did:plc:alice/sh.tangled.repo/meow",
		rkey: "meow",
		name: "meow",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.pds.tngl.boltless.dev",
		repoDid: "did:plc:meow",
		knot: "knot1.tangled.sh",
		description: "a small repository",
		defaultBranch: Promise.resolve("main")
	};

	const { Story } = defineMeta({
		title: "Repo/RepoForkForm",
		component: RepoForkForm,
		args: {
			repo,
			bobbinUrl: "https://bobbin.example.test",
			knots: Promise.resolve(["knot1.tangled.sh", "knot2.tangled.sh"]),
			spindles: Promise.resolve(["spindle.tangled.sh"])
		}
	});
</script>

<Story name="Skeleton fixture" parameters={{ auth: true }} />
