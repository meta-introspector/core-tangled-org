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

<Story name="Owner instructions" asChild parameters={owner}>
	<EmptyRepo repo={ownerRepo} hasSshKey={false} />
</Story>
<Story name="Owner with SSH key" asChild parameters={owner}>
	<EmptyRepo repo={ownerRepo} hasSshKey={true} />
</Story>
<Story name="Visitor" asChild parameters={{ auth: false }}>
	<EmptyRepo repo={otherRepo} />
</Story>
