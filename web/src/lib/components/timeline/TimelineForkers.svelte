<script lang="ts">
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import TimelineCard from "#lib/components/timeline/TimelineCard.svelte";
	import TimelineTargetHeader from "#lib/components/timeline/TimelineTargetHeader.svelte";
	import { toRepoCard, repoHref, repoOwner } from "#lib/components/timeline/mappers.ts";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { RepoEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	let { items, signedIn = false }: { items: TimelineEvent<RepoEvent>[]; signedIn?: boolean } =
		$props();

	const source = $derived(items[0].event.source!);
</script>

<TimelineCard>
	{#snippet header()}
		<TimelineTargetHeader
			actors={items.map((item) => item.event.repo.owner)}
			verb="forked"
			eventAt={items[0].eventAt}
		>
			<a href={repoHref(source)} class="text-foreground-default hover:underline"
				>{repoOwner(source)}/{source.slug}</a
			>
		</TimelineTargetHeader>
	{/snippet}

	<RepoCard
		repo={toRepoCard(source)}
		starButton={signedIn}
		border={false}
		background={false}
		padding="none"
		class="flex min-h-24 flex-col"
	/>
</TimelineCard>
