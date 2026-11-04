<script lang="ts">
	import { page } from "$app/state";
	import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";
	import { Skeleton } from "skullet/svelte";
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
		{@const markup = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: repo.git.defaultBranch, // TODO: we don't need ref to render non-git markup
			host: page.url.host,
			camo: data.publicConfig?.camoEnabled
		}}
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
