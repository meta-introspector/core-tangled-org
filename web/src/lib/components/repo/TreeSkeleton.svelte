<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import FileTree from "#lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "#lib/components/repo/LastCommitPanel.svelte";
	import TreeHeader from "#lib/components/repo/TreeHeader.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import {
		skeletonTreeCommit,
		skeletonTreeEntries
	} from "#lib/components/repo/TreeSkeleton.samples.ts";
</script>

<Skeleton loading>
	<Card padding="none" class="relative mx-auto w-full p-md">
		<TreeHeader
			ownerHandle="alice"
			repoName="tangled"
			ref="main"
			path="src/lib"
			entries={skeletonTreeEntries}
		/>
		<LastCommitPanel ownerHandle="alice" repoName="tangled" commit={skeletonTreeCommit} />
		<FileTree
			ownerHandle="alice"
			repoName="tangled"
			ref="main"
			entries={skeletonTreeEntries}
			path="src/lib"
			withMessage
		/>
	</Card>
</Skeleton>
