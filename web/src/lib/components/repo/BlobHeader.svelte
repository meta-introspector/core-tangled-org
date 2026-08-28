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
	import Separator from "$lib/components/ui/Separator.svelte";
	import { LANGUAGE_COLORS, LANGUAGE_COLOR_FALLBACK } from "$lib/components/repo/languageColors";
	import RefChip from "$lib/components/repo/RefChip.svelte";
	import RepoCrumbs from "$lib/components/repo/RepoCrumbs.svelte";
	import { baseName, fileHistoryHref, rawBlobHref } from "$lib/components/repo/urls";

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
		showBlame?: boolean;
		blame?: boolean;
		blameLoading?: boolean;
		blameError?: string | null;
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
		showBlame = false,
		blame = $bindable(false),
		blameLoading = false,
		blameError = null,
		copyText = null
	}: Props = $props();

	const rawHref = $derived(rawBlobHref(ownerHandle, repoName, ref, path));
	const historyHref = $derived(fileHistoryHref(ownerHandle, repoName, ref, path));
	const fileName = $derived(baseName(path));

	const showLines = $derived(lines !== null && view === "code");
	const showWrapToggle = $derived(showWrap && hasTextView(kind) && view === "code");
	const showBlameToggle = $derived(showBlame && hasTextView(kind) && view === "code");
	const languageColor = $derived(
		language ? (LANGUAGE_COLORS[language] ?? LANGUAGE_COLOR_FALLBACK) : null
	);
</script>

<div
	class="mb-2 flex flex-col gap-3 typography-paragraph-regular md:mb-4 md:grid md:grid-cols-[minmax(0,1fr)_auto] md:items-center md:gap-4"
>
	<div class="flex min-w-0 items-center justify-between gap-3 md:justify-start">
		<RepoCrumbs {ownerHandle} {repoName} {ref} {path} />

		<div
			class="flex shrink-0 items-center gap-2 typography-paragraph-small text-foreground-muted"
		>
			{#if sizeLabel}
				<span>{sizeLabel}</span>
			{/if}
			{#if sizeLabel && showLines}
				<Separator variant="dot" />
			{/if}
			{#if showLines}
				<span>{lines} {lines === 1 ? "line" : "lines"}</span>
			{/if}
		</div>
	</div>

	<div class="flex flex-col gap-4 whitespace-nowrap md:flex-row md:items-center md:gap-2">
		<div class="flex items-center gap-4 max-md:justify-between md:flex-row-reverse md:px-2">
			{#if language && languageColor}
				<div class="flex w-fit items-center gap-2 px-1 typography-paragraph-small md:px-0">
					<ColorBall color={languageColor} />
					{language}
				</div>
			{/if}
			<RefChip
				{ownerHandle}
				{repoName}
				{ref}
				class="typography-paragraph-small max-md:ms-auto"
			/>
		</div>

		{#if kind !== "submodule"}
			<div class="flex items-center gap-2 max-md:justify-between">
				{#if showWrapToggle || showBlameToggle || hasRenderedView(kind)}
					<div class="flex items-center gap-2">
						{#if showBlameToggle}
							<Checkbox
								bind:checked={blame}
								aria-busy={blameLoading}
								title={blameError ?? undefined}
								class="px-2 text-foreground-muted"
							>
								{blameLoading ? "Blame…" : "Blame"}
							</Checkbox>
						{/if}
						{#if showWrapToggle}
							<Checkbox bind:checked={wrap} class="px-2 text-foreground-muted">
								Wrap
							</Checkbox>
						{/if}
						{#if hasRenderedView(kind)}
							<ButtonGroup>
								<Button
									size="small"
									icon={CodeXml}
									aria-pressed={view === "code"}
									{...segmentProps(view === "code")}
									onclick={() => (view = "code")}
									title="View source"
								/>
								<Button
									size="small"
									icon={Eye}
									aria-pressed={view === "rendered"}
									{...segmentProps(view === "rendered")}
									onclick={() => (view = "rendered")}
									title="View rendered"
								/>
							</ButtonGroup>
						{/if}
					</div>
				{/if}
				<ButtonGroup class="max-md:ms-auto">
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
					/>
					<Button
						size="small"
						href={historyHref}
						title="File history"
						aria-label="File history"
						icon={History}
					/>
				</ButtonGroup>
			</div>
		{/if}
	</div>
</div>
