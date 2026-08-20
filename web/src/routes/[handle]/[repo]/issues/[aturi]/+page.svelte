<script lang="ts">
	import type { PageData } from "./$types";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoIssuesIssuethreadviewSkeletonFixture from "$lib/bones/repo-issues-issuethreadview--skeleton-fixture.bones.json";
	import IssueThreadView from "$lib/components/repo/issues/IssueThreadView.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data }: { data: PageData } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoIssuesIssuethreadviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{@const result = await data.page}
	{#if result.kind === "ok"}
		<IssueThreadView
			issue={result.issue}
			comments={result.comments}
			markup={result.markup}
			{repo}
			bobbinUrl={data.publicConfig?.bobbinUrl}
		/>
	{:else if result.kind === "not-found"}
		<EmptyState message="Issue not found." />
	{:else if result.kind === "error"}
		<ErrorAlert label={result.message} />
	{/if}
</Pending>
