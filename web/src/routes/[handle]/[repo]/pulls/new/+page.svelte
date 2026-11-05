<script lang="ts">
	import { page } from "$app/state";
	import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { Skeleton } from "skullet/svelte";
	import {
		sampleCompose,
		sampleComposeRepo
	} from "#lib/components/repo/pulls/PullCompose.samples.ts";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading>
			<PullCompose
				markup={{ repo: "", ref: "main", host: page.url.host }}
				ownerHandle=""
				repoName=""
				repoDid=""
				repo={sampleComposeRepo}
				bobbinUrl={data.publicConfig.bobbinUrl}
				compose={sampleCompose}
			/>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	{@const compose = await data.compose}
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
</Pending>
