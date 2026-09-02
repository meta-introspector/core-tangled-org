<script lang="ts">
	import ArrowRight from "$icon/arrow-right";
	import Eye from "$icon/eye";
	import type { DiffFile, DiffStat } from "$lib/api/diff";
	import type { FileDiffMetadata } from "@pierre/diffs";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import type { Snippet } from "svelte";
	import DiffCardChrome from "$lib/components/repo/DiffCardChrome.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import PierreDiff from "$lib/components/repo/PierreDiff.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";

	interface Props {
		file: DiffFile;
		// resolved display path (new name, falling back to old)
		name: string;
		stat: DiffStat;
		// pierre's structured diff, absent for binaries
		fileDiff?: FileDiffMetadata;
		// server-prerendered shadow dom for fileDiff
		prerenderedHTML?: string;
		// side-by-side or stacked
		diffStyle?: DiffStyle;
		// blob route for the "view file" link, hidden when absent
		blobUrl?: string;
		open?: boolean;
		// review-button slot on the file header (pull pages)
		headerActions?: Snippet<[DiffFile]>;
	}

	let {
		file,
		name,
		stat,
		fileDiff,
		prerenderedHTML,
		diffStyle = "unified",
		blobUrl,
		open = $bindable(true),
		headerActions
	}: Props = $props();
</script>

<DiffCardChrome id="file-{name}" bind:open stickyTop="commit">
	{#snippet header()}
		<DiffStatPill {stat} size="small" />
		<div class="flex items-center gap-2 overflow-x-auto">
			{#if file.name.old && file.name.new && file.name.old !== file.name.new}
				{file.name.old}
				<ArrowRight class="size-4" />
				{file.name.new}
			{:else}
				{name}
			{/if}
		</div>
	{/snippet}

	{#snippet actions()}
		{#if blobUrl}
			<Button
				href={blobUrl as "/"}
				variant="ghost"
				size="small"
				icon={Eye}
				class="hidden md:inline-flex"
				onclick={(event) => event.stopPropagation()}
			>
				View file
			</Button>
		{/if}
		{@render headerActions?.(file)}
	{/snippet}

	{#snippet body()}
		{#if file.is_binary}
			<EmptyState
				size="inline"
				message="This is a binary file and will not be displayed."
				class="justify-center p-4"
			/>
		{:else}
			<PierreDiff
				files={fileDiff ? [fileDiff] : []}
				{diffStyle}
				prerenderedHTML={[prerenderedHTML]}
			/>
		{/if}
	{/snippet}
</DiffCardChrome>
