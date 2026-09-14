<script lang="ts">
	import type { Snippet } from "svelte";
	import ArrowRight from "$icon/arrow-right";
	import Eye from "$icon/eye";
	import type { SvelteMap } from "svelte/reactivity";
	import Button from "$lib/components/ui/Button.svelte";
	import DiffStatPill from "$lib/components/repo/DiffStatPill.svelte";
	import FileCardHeader from "$lib/components/repo/FileCardHeader.svelte";
	import type { CodeViewFile } from "$lib/components/repo/DiffCodeView.svelte";

	interface Props {
		file: CodeViewFile;
		openState: SvelteMap<string, boolean>;
		noteState?: SvelteMap<string, string>;
		note?: string;
		blobUrl?: string;
		headerActions?: Snippet<[string]>;
		onToggle?: () => void;
	}

	let { file, openState, noteState, note, blobUrl, headerActions, onToggle }: Props = $props();

	const open = $derived(openState.get(file.key) ?? true);
	const empty = $derived(file.stat.insertions === 0 && file.stat.deletions === 0);
	const renamed = $derived(
		file.oldName != null && file.oldName !== "" && file.oldName !== file.name
	);
	const liveNote = $derived(
		note ?? noteState?.get(file.key) ?? (empty ? "no changes to the file itself" : undefined)
	);
</script>

<FileCardHeader {open} collapsible={!empty && onToggle != null} spacer={empty} {onToggle}>
	{#snippet title()}
		<DiffStatPill stat={file.stat} size="small" />
		<div class="flex items-center gap-2 overflow-x-auto">
			{#if renamed}
				{file.oldName}
				<ArrowRight class="size-4" />
				{file.name}
			{:else}
				<span>{file.name}</span>
			{/if}
		</div>
		{#if liveNote}
			<span class="typography-paragraph-small text-foreground-muted">{liveNote}</span>
		{/if}
	{/snippet}

	{#snippet actions()}
		{#if blobUrl}
			<Button
				href={blobUrl as "/"}
				variant="ghost"
				size="small"
				icon={Eye}
				class="hidden md:inline-flex"
			>
				View file
			</Button>
		{/if}
		{@render headerActions?.(file.key)}
	{/snippet}
</FileCardHeader>
