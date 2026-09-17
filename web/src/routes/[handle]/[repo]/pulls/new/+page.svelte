<script lang="ts">
	import PageHead from "$lib/components/seo/PageHead.svelte";
	import { page } from "$app/state";
	import PullCompose from "$lib/components/repo/pulls/PullCompose.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoPullsPullcomposeDefault from "$lib/bones/repo-pulls-pullcompose--default.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	let defaultBranch = $state("main");
	$effect(() => {
		void Promise.resolve(data.repo)
			.then((r) => r.defaultBranch)
			.then((b) => {
				defaultBranch = b;
			});
	});
</script>

<PageHead
	noindex
	title="New pull · {decodeURIComponent(page.params.handle ?? '')}/{decodeURIComponent(
		page.params.repo ?? ''
	)}"
/>

<TabPanel class="py-6">
	<Pending>
		{#snippet skeleton()}
			<Bones capture={repoPullsPullcomposeDefault} />
		{/snippet}
		{@const repo = await data.repo}
		{@const compose = await data.compose}
		{@const markup = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: defaultBranch,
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
			knotMirrorUrl={data.publicConfig.knotMirrorUrl}
			{compose}
		/>
	</Pending>
</TabPanel>
