<script lang="ts">
	import CompareView from "#lib/components/repo/CompareView.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import repoDiffviewSkeletonFixtureCollapsed from "#lib/bones/repo-diffview--skeleton-fixture-collapsed.bones.json";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<!-- the base and compare pickers, then the diff -->
		<div class="flex flex-col gap-md" aria-hidden="true">
			<Card class="flex flex-col gap-3 sm:flex-row sm:items-end">
				{#each ["Base", "Compare"] as field (field)}
					<div class="flex min-w-48 flex-col gap-1.5">
						<div class="h-4 w-16 bone-pulse rounded-sm bg-background-muted"></div>
						<div class="h-8 bone-pulse rounded-md bg-background-muted"></div>
					</div>
				{/each}
			</Card>
			<Bones capture={repoDiffviewSkeletonFixtureCollapsed} />
		</div>
	{/snippet}
	{@const repo = await data.repo}
	<CompareView {repo} bobbinUrl={data.publicConfig.bobbinUrl} compare={await data.compare} />
</Pending>
