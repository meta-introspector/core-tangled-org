<script lang="ts">
	import CodeXml from "$icon/code-xml";
	import Download from "$icon/download";
	import ExternalLink from "$icon/external-link";
	import Eye from "$icon/eye";
	import History from "$icon/history";
	import { hasRenderedView, hasTextView, type BlobKind, type BlobViewMode } from "$lib/api/blob";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import ColorBall from "$lib/components/ui/ColorBall.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import { LANGUAGE_COLORS, LANGUAGE_COLOR_FALLBACK } from "./language-colors";
	import RefChip from "./RefChip.svelte";
	import RepoCrumbs from "./RepoCrumbs.svelte";
	import { baseName, fileHistoryHref, rawBlobHref } from "./urls";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ref: string;
		path: string;
		kind: BlobKind;
		// enry language name. the blob xrpc does not expose one yet
		language?: string | null;
		sizeLabel?: string | null;
		lines?: number | null;
		view?: BlobViewMode;
		wrap?: boolean;
		showWrap?: boolean;
		copyText?: string | null;
	}

	let {
		ownerHandle,
		repoName,
		ref,
		path,
		kind,
		language = null,
		sizeLabel = null,
		lines = null,
		view = $bindable("code"),
		wrap = $bindable(false),
		showWrap = false,
		copyText = null
	}: Props = $props();

	const rawHref = $derived(rawBlobHref(ownerHandle, repoName, ref, path));
	const historyHref = $derived(fileHistoryHref(ownerHandle, repoName, ref, path));
	const fileName = $derived(baseName(path));

	const showLines = $derived(lines !== null && view === "code");
	const showWrapToggle = $derived(showWrap && hasTextView(kind) && view === "code");
	const languageColor = $derived(
		language ? (LANGUAGE_COLORS[language] ?? LANGUAGE_COLOR_FALLBACK) : null
	);
</script>

<div class="mb-2 flex flex-wrap items-center justify-between gap-2 typography-paragraph-regular">
	<div class="flex min-w-0 items-center gap-3">
		<RepoCrumbs {ownerHandle} {repoName} {ref} {path} />

		<div class="flex items-center gap-2 text-foreground-muted">
			{#if sizeLabel}
				<span>{sizeLabel}</span>
			{/if}
			{#if sizeLabel && showLines}
				<span class="select-none" aria-hidden="true">&middot;</span>
			{/if}
			{#if showLines}
				<span>{lines} {lines === 1 ? "line" : "lines"}</span>
			{/if}
		</div>
	</div>

	<div class="flex flex-wrap items-center gap-2 whitespace-nowrap max-md:order-3 max-md:w-full">
		{#if showWrapToggle}
			<Checkbox bind:checked={wrap} class="px-2 text-foreground-muted">Wrap</Checkbox>
		{/if}
		<RefChip {ownerHandle} {repoName} {ref} />
		{#if language && languageColor}
			<div
				class="flex w-fit items-center gap-2 rounded-sm border border-background-canvas bg-background-canvas px-2 py-1 whitespace-nowrap"
			>
				<ColorBall color={languageColor} />
				{language}
			</div>
		{/if}
		{#if kind !== "submodule"}
			{#if hasRenderedView(kind)}
				<ButtonGroup>
					<Button
						size="small"
						icon={CodeXml}
						aria-pressed={view === "code"}
						{...segmentProps(view === "code")}
						onclick={() => (view = "code")}
					>
						Source
					</Button>
					<Button
						size="small"
						icon={Eye}
						aria-pressed={view === "rendered"}
						{...segmentProps(view === "rendered")}
						onclick={() => (view = "rendered")}
					>
						Preview
					</Button>
				</ButtonGroup>
			{/if}
			<ButtonGroup>
				{#if copyText !== null}
					<CopyButton
						value={copyText}
						variant="default"
						label="Copy contents"
						title="Copy contents"
					/>
				{/if}
				<Button
					size="small"
					href={rawHref}
					download={fileName}
					title="Download"
					aria-label="Download"
					icon={Download}
				/>
				<Button
					size="small"
					href={rawHref}
					target="_blank"
					title="Open raw file"
					icon={ExternalLink}
					iconSide="right"
				>
					Raw
				</Button>
				<Button
					size="small"
					href={historyHref}
					title="File history"
					aria-label="File history"
					icon={History}
				/>
			</ButtonGroup>
		{/if}
	</div>
</div>
