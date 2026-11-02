<script lang="ts">
	import { page } from "$app/state";
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import { Skeleton } from "skullet/svelte";
	import { skeletonTags } from "#lib/components/repo/TagList.samples.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import TagIcon from "$icon/tag";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";

	let { data } = $props();
</script>

<Pending key={page.url.search}>
	{#snippet skeleton()}
		<Skeleton loading>
			<Card padding="none" class="flex flex-col">
				{#each skeletonTags as tag (tag.name)}
					<TagCard ownerHandle="" repoName="" {tag} />
				{/each}
			</Card>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	{@const tags = await data.tags}
	{@const access = await data.viewerAccess}
	<!-- the same card and header as the commit log, a divider between releases -->
	<Card padding="none">
		<h2 class="p-md">
			<PanelHeader title="Tags" icon={TagIcon} />
		</h2>
		{#if tags.length === 0}
			<EmptyState
				size="inline"
				message="This repository has no tags."
				class="justify-center border-t border-border-default py-xl"
			/>
		{/if}
		<div class="flex flex-col divide-y divide-border-default border-t border-border-default">
			{#each tags as tag (tag.name)}
				<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag}>
					<TagArtifacts
						artifacts={tag.artifacts ?? []}
						oid={tag.commitHash}
						base={`/${repo.ownerHandle}/${repo.name}`}
						repoDid={repo.repoDid}
						knot={repo.knot}
						canPush={access.canPush}
					/>
				</TagCard>
			{/each}
		</div>
	</Card>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="mt-md" />
