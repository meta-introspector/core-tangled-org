<script lang="ts">
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import { Skeleton } from "skullet/svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { skeletonTags } from "#lib/components/repo/TagList.samples.ts";
	import { NO_ACCESS } from "#lib/api/access.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";
	import { joined } from "#lib/joined.ts";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.tags, data.viewerAccess));
</script>

<Skeleton
	data={listed}
	sample={[chromeRepo, skeletonTags, NO_ACCESS]}
	label="Loading tags"
	errorMessage={rethrow}
>
	{#snippet children([repo, tags, access])}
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
	{/snippet}
</Skeleton>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="mt-md" />
