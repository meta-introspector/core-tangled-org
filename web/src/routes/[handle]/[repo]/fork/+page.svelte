<script lang="ts">
	import Meta from "$lib/components/seo/Meta.svelte";
	import { page } from "$app/state";
	import repoRepoforkformSkeletonFixture from "$lib/bones/repo-repoforkform--skeleton-fixture.bones.json";
	import RepoForkForm from "$lib/components/repo/RepoForkForm.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Meta
	noindex
	title="Fork · {decodeURIComponent(page.params.handle ?? '')}/{decodeURIComponent(
		page.params.repo ?? ''
	)}"
/>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoforkformSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	<RepoForkForm
		{repo}
		bobbinUrl={data.publicConfig.bobbinUrl}
		knots={data.knots}
		spindles={data.spindles}
	/>
</Pending>
