<script lang="ts">
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoPullsPullcomposeDefault from "#lib/bones/repo-pulls-pullcompose--default.bones.json";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoPullsPullcomposeDefault} />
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
