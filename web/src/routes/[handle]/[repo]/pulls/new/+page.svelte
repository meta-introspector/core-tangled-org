<script lang="ts">
	import { page } from "$app/state";
	import PullCompose from "$lib/components/repo/pulls/PullCompose.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	const markup = $derived({
		repo: `${data.repo.ownerHandle}/${data.repo.name}`,
		ref: data.repo.defaultBranch,
		host: page.url.host,
		camo: data.publicConfig?.camoEnabled
	});
</script>

<svelte:head>
	<title>New pull &middot; {data.repo.ownerHandle}/{data.repo.name} &middot; Tangled</title>
</svelte:head>

<TabPanel class="py-6">
	<PullCompose
		{markup}
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		repoDid={data.repo.repoDid ?? ""}
		repo={data.repo}
		bobbinUrl={data.publicConfig.bobbinUrl}
		knotMirrorUrl={data.publicConfig.knotMirrorUrl}
		compose={data}
	/>
</TabPanel>
