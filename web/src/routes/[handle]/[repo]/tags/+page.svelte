<script lang="ts">
	import { page } from "$app/state";
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import { Skeleton } from "skullet/svelte";
	import { skeletonTags } from "#lib/components/repo/TagList.samples.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";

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
	<Card padding="none" class="flex flex-col">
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
	</Card>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="mt-md" />
