<script lang="ts">
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import {
		sampleCompose,
		sampleComposeRepo
	} from "#lib/components/repo/pulls/PullCompose.samples.ts";

	let { data } = $props();

	const composing = $derived(joined(data.repo, data.compose));
</script>

<Skeleton
	data={composing}
	sample={[sampleComposeRepo, sampleCompose]}
	label="Loading pull form"
	errorMessage={rethrow}
>
	{#snippet children([repo, compose])}
		{@const markup = repoMarkupContext(
			`${repo.ownerHandle}/${repo.name}`,
			repo.git.defaultBranch
		)}
		<PullCompose
			{markup}
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			repoDid={repo.repoDid ?? ""}
			{repo}
			bobbinUrl={data.publicConfig.bobbinUrl}
			{compose}
		/>
	{/snippet}
</Skeleton>
