<script lang="ts">
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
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
				markup={repoMarkupContext("", "main")}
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
	{@const markup = repoMarkupContext(`${repo.ownerHandle}/${repo.name}`, repo.git.defaultBranch)}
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
