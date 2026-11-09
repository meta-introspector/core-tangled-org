<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import CompareView from "#lib/components/repo/CompareView.svelte";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import { deps as sampleDeps } from "#lib/components/repo/DiffView.samples.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<!-- the base and compare pickers, then the diff -->
		<div class="flex flex-col gap-md">
			<Skeleton loading>
				<Card class="flex flex-col gap-3 sm:flex-row sm:items-end">
					{#each ["Base", "Compare"] as field (field)}
						<div class="flex min-w-48 flex-col gap-1.5">
							<div skullet-block class="h-4 w-16"></div>
							<div skullet-block class="h-8"></div>
						</div>
					{/each}
				</Card>
			</Skeleton>
			<DiffView deps={sampleDeps} loading treeCollapsed />
		</div>
	{/snippet}
	{@const repo = await data.repo}
	<CompareView {repo} bobbinUrl={data.publicConfig.bobbinUrl} compare={await data.compare} />
</Pending>
