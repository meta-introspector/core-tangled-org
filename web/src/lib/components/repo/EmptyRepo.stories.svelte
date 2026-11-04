<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import EmptyRepo from "#lib/components/repo/EmptyRepo.svelte";
	import { repo as ownerRepo } from "#fixtures/repo.ts";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";

	const otherRepo: GitRepoInfo = {
		...ownerRepo,
		ownerDid: "did:plc:other",
		ownerHandle: "olaren.test"
	};

	const owner = {
		auth: { accounts: [{ did: ownerRepo.ownerDid, handle: ownerRepo.ownerHandle }] }
	};

	const { Story } = defineMeta({
		title: "Repo/EmptyRepo",
		component: EmptyRepo,
		tags: ["autodocs"]
	});
</script>

<Story
	name="Owner instructions"
	parameters={owner}
	args={{
		hasSshKey: false,
		repo: ownerRepo,
		canPush: true
	}}
/>
<Story
	name="Owner with SSH key"
	parameters={owner}
	args={{
		hasSshKey: true,
		repo: ownerRepo,
		canPush: true
	}}
/>
<Story
	name="Visitor"
	parameters={{ auth: false }}
	args={{
		repo: otherRepo,
		canPush: false
	}}
/>
