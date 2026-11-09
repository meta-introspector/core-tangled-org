<script lang="ts">
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { annotated } from "#lib/components/repo/TagCard.samples.ts";
	import { NO_ACCESS } from "#lib/api/access.ts";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";
	import { joined } from "#lib/joined.ts";
	import { tagCard as tagOgCard } from "#lib/seo/og.ts";

	let { data } = $props();

	const named = $derived(joined(data.repo, data.tag));
	const detail = $derived(joined(data.repo, data.tag, data.artifacts, data.viewerAccess));
</script>

<Pending>
	{@const [repo, tag] = await named}
	<Meta
		title="{tag.name} · {repo.ownerHandle}/{repo.name} · Tangled"
		description={tag.message?.trim() ||
			`Tag ${tag.name} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
		type="article"
		image={tagOgCard(repo, tag, data.publicConfig.ogreUrl)}
	/>
</Pending>

<Card padding="none">
	<Skeleton
		data={detail}
		sample={[chromeRepo, annotated, [], NO_ACCESS]}
		label="Loading tag"
		errorMessage={rethrow}
	>
		{#snippet children([repo, tag, artifacts, access])}
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag} link={false}>
				<TagArtifacts
					{artifacts}
					oid={tag.commitHash}
					base={`/${repo.ownerHandle}/${repo.name}`}
					repoDid={repo.repoDid}
					knot={repo.knot}
					canPush={access.canPush}
				/>
			</TagCard>
		{/snippet}
	</Skeleton>
</Card>
