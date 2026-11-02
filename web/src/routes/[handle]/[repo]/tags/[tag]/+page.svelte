<script lang="ts">
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import { Skeleton } from "skullet/svelte";
	import { annotated } from "#lib/components/repo/TagCard.samples.ts";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";
	import { tagCard as tagOgCard } from "#lib/seo/og.ts";

	let { data } = $props();
</script>

<Card padding="none">
	<Pending>
		{#snippet skeleton()}
			<Skeleton loading>
				<TagCard ownerHandle="" repoName="" tag={annotated} />
			</Skeleton>
		{/snippet}
		{@const repo = await data.repo}
		{@const tag = await data.tag}
		{@const artifacts = await data.artifacts}
		{@const access = await data.viewerAccess}
		<Meta
			title="{tag.name} · {repo.ownerHandle}/{repo.name} · Tangled"
			description={tag.message?.trim() ||
				`Tag ${tag.name} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
			type="article"
			image={tagOgCard(repo, tag, data.publicConfig.ogreUrl)}
		/>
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
	</Pending>
</Card>
