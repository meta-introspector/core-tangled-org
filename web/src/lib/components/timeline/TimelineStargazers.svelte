<script lang="ts">
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import TimelineCard from "#lib/components/timeline/TimelineCard.svelte";
	import TimelineTargetHeader from "#lib/components/timeline/TimelineTargetHeader.svelte";
	import { toRepoCard, repoOwner } from "#lib/components/timeline/mappers.ts";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { StarEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	let { items, signedIn = false }: { items: TimelineEvent<StarEvent>[]; signedIn?: boolean } =
		$props();

	const repo = $derived(items[0].event.repo);
</script>

<TimelineCard padded={false}>
	{#snippet header()}
		<TimelineTargetHeader
			actors={items.map((item) => item.event.actor)}
			verb="starred"
			eventAt={items[0].eventAt}
		>
			<span class="text-foreground-default">{repoOwner(repo)}/{repo.slug}</span>
		</TimelineTargetHeader>
	{/snippet}

	<RepoCard
		repo={toRepoCard(repo)}
		starButton={signedIn}
		border={false}
		background={false}
		class="flex min-h-24 flex-col rounded-none"
	/>
</TimelineCard>
