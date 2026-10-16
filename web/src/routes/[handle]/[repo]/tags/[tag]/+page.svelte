<script lang="ts">
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import tagCard from "#lib/bones/repo-tagcard--annotated.bones.json";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { tagCard as tagOgCard } from "#lib/seo/og.ts";

	let { data } = $props();
</script>

<section class="rounded-md bg-background-default px-xl py-md">
	<Pending>
		{#snippet skeleton()}
			<Bones capture={tagCard} />
		{/snippet}
		{@const repo = await data.repo}
		{@const tag = await data.tag}
		<Meta
			title="{tag.name} · {repo.ownerHandle}/{repo.name} · Tangled"
			description={tag.message?.trim() ||
				`Tag ${tag.name} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
			type="article"
			image={tagOgCard(repo, tag, data.publicConfig.ogreUrl)}
		/>
		<div class="flex flex-col py-xs">
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag} />
		</div>
	</Pending>
</section>
