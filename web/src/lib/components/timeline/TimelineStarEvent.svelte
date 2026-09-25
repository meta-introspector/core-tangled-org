<script lang="ts">
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import TimelineGroup from "$lib/components/timeline/TimelineGroup.svelte";
	import { toRepoCard, repoHref } from "$lib/components/timeline/mappers";
	import type { TimelineEvent } from "$lib/components/timeline/group";
	import type * as ShTangledActorDefs from "$lib/api/lexicons/types/sh/tangled/actor/defs";
	import type { StarEvent } from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";

	let {
		actor,
		items,
		signedIn = false
	}: {
		actor: ShTangledActorDefs.ProfileViewBasic;
		items: TimelineEvent<StarEvent>[];
		signedIn?: boolean;
	} = $props();
</script>

<TimelineGroup {actor} verb="starred" plural="repositories" {items}>
	{#snippet name(event)}
		<a href={repoHref(event.repo)} class="text-foreground-default"
			>{event.repo.owner.handle}/{event.repo.slug}</a
		>
	{/snippet}
	{#snippet row(event)}
		<RepoCard
			repo={toRepoCard(event.repo)}
			starButton={signedIn}
			border={false}
			background={false}
			padding="none"
		/>
	{/snippet}
</TimelineGroup>
