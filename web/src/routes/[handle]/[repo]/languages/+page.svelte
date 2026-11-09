<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import LanguageStats from "#lib/components/repo/LanguageStats.svelte";
	import { skeletonLanguages } from "#lib/components/repo/RepoIndexPanel.samples.ts";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading label="Loading languages">
			<LanguageStats languages={skeletonLanguages} />
		</Skeleton>
	{/snippet}
	<LanguageStats languages={await data.languages} />
</Pending>
