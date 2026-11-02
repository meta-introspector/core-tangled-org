<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import RepoIndexPanel from "#lib/components/repo/RepoIndexPanel.svelte";
	import {
		skeletonIndexContent,
		skeletonLanguages,
		skeletonRepo
	} from "#lib/components/repo/RepoIndexPanel.samples.ts";
</script>

<Skeleton loading>
	<RepoIndexPanel
		repo={skeletonRepo}
		content={skeletonIndexContent}
		languages={skeletonLanguages}
		bobbinUrl="https://bobbin.tangled.org"
	/>
</Skeleton>
