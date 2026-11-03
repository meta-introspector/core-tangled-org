<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import EmptyRepo from "#lib/components/repo/EmptyRepo.svelte";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";

	const ownerDid = "did:plc:owner";
	const ownerRepo: GitRepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid,
		ownerHandle: "nel.test",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		git: { defaultBranch: "main", isEmpty: false }
	};
	const otherRepo: GitRepoInfo = {
		...ownerRepo,
		ownerDid: "did:plc:other",
		ownerHandle: "olaren.test"
	};

	const owner = { auth: { accounts: [{ did: ownerDid, handle: "nel.test" }] } };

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
