<script lang="ts">
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import tagCard from "#lib/bones/repo-tagcard--annotated.bones.json";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { ifPublic } from "#lib/api/public.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";
	import { tagCard as tagOgCard } from "#lib/seo/og.ts";

	let { data } = $props();
</script>

<Card padding="none">
	<Pending>
		{#snippet skeleton()}
			<Bones capture={tagCard} />
		{/snippet}
		{@const repo = await data.repo}
		{@const tag = await data.tag}
		{@const artifacts = await data.artifacts}
		{@const access = await data.viewerAccess}
		{@const title = `${tag.name} · ${repo.ownerHandle}/${repo.name} · Tangled`}
		{#if ifPublic(repo)}
			<Meta
				{title}
				description={tag.message?.trim() ||
					`Tag ${tag.name} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
				type="article"
				image={tagOgCard(repo, tag, data.publicConfig.ogreUrl)}
			/>
		{:else}
			<PageTitle {title} />
		{/if}
		<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag}>
			<TagArtifacts
				{artifacts}
				oid={tag.commitHash}
				base={`/${repo.ownerHandle}/${repo.name}`}
				repoDid={repo.repoDid}
				{repo}
				canPush={access.canPush}
			/>
		</TagCard>
	</Pending>
</Card>
