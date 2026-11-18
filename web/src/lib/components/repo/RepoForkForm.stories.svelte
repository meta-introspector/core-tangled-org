<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	const repo: RepoInfo = {
		uri: "at://did:plc:alice/sh.tangled.repo/meow",
		rkey: "meow",
		name: "meow",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.tngl.sh",
		repoDid: "did:plc:meow",
		knot: "knot1.tangled.sh",
		private: false,
		description: "a small repository",
		git: { defaultBranch: "main", isEmpty: false }
	};

	const { Story } = defineMeta({
		title: "Repo/RepoForkForm",
		component: RepoForkForm,
		args: {
			repo,
			bobbinUrl: "https://bobbin.example.test"
		}
	});
</script>

<Story name="Skeleton fixture" parameters={{ auth: true }} />
