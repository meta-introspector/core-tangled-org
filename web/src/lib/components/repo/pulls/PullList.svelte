<script lang="ts">
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import PullCard from "./PullCard.svelte";
	import type { PullSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pulls: PullSummary[];
	}

	let { ownerHandle, repoName, pulls }: Props = $props();
</script>

{#if pulls.length === 0}
	<EmptyState message="No PRs yet." />
{:else}
	<div class="flex flex-col gap-2">
		{#each pulls as pull (pull.rkey)}
			<PullCard {ownerHandle} {repoName} {pull} />
		{/each}
	</div>
{/if}
