<script lang="ts">
	import CodeXml from "$icon/code-xml";
	import Download from "$icon/download";
	import ExternalLink from "$icon/external-link";
	import Eye from "$icon/eye";
	import History from "$icon/history";
	import Search from "$icon/search";
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import {
		hasRenderedView,
		hasTextView,
		type BlobKind,
		type BlobViewMode
	} from "#lib/api/blob.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import CopyMenuItem from "#lib/components/ui/CopyMenuItem.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import RefChip from "#lib/components/repo/RefChip.svelte";
	import RepoCrumbs from "#lib/components/repo/RepoCrumbs.svelte";
	import { baseName } from "#lib/components/repo/urls.ts";
	import { plural } from "#lib/format.ts";

	interface Props {
		path: string;
		repo?: { ownerHandle: string; repoName: string; ref: string } | null;
		rawHref: ResolvedPathname;
		historyHref?: ResolvedPathname | null;
		kind: BlobKind;
		// enry language name. the blob xrpc does not expose one yet
		language?: string | null;
		sizeLabel?: string | null;
		lines?: number | null;
		timeLabel?: string | null;
		view?: BlobViewMode;
		wrap?: boolean;
		showWrap?: boolean;
		showBlame?: boolean;
		blame?: boolean;
		blameLoading?: boolean;
		blameError?: string | null;
		copyText?: string | (() => string) | null;
		onsearch?: () => void;
	}

	let {
		path,
		repo = null,
		rawHref,
		historyHref = null,
		kind,
		language = null,
		sizeLabel = null,
		lines = null,
		timeLabel = null,
		view = $bindable("code"),
		wrap = $bindable(false),
		showWrap = false,
		showBlame = false,
		blame = $bindable(false),
		blameLoading = false,
		blameError = null,
		copyText = null,
		onsearch
	}: Props = $props();

	const fileName = $derived(baseName(path));
	// the raw redirect lands on another origin, where only the server can name the file
	const downloadHref = $derived(repo ? (`${rawHref}?download` as ResolvedPathname) : rawHref);

	const showWrapToggle = $derived(showWrap && hasTextView(kind) && view === "code");
	const showBlameToggle = $derived(showBlame && hasTextView(kind) && view === "code");
	const languageColor = $derived(
		language ? (LANGUAGE_COLORS[language] ?? LANGUAGE_COLOR_FALLBACK) : null
	);
	const hasStats = $derived(sizeLabel || lines !== null || timeLabel);
</script>

<!-- whatever no longer fits beside the crumbs drops to its own line, leaving the file name readable -->
<div
	class="mb-xs flex flex-col gap-sm typography-paragraph-regular md:mb-md md:flex-row md:flex-wrap md:items-center md:gap-x-md"
>
	{#if repo}
		<div class="flex min-w-0 md:max-w-full">
			<RepoCrumbs
				ownerHandle={repo.ownerHandle}
				repoName={repo.repoName}
				ref={repo.ref}
				{path}
			/>
		</div>
	{/if}

	<div
		class="flex min-w-0 flex-wrap items-center gap-x-sm gap-y-xs md:max-w-full md:flex-[1_0_auto]"
	>
		<!-- each group stays whole and wraps as a unit; the ball and "at" set them apart -->
		<div
			class="flex min-w-0 flex-wrap items-center gap-x-md gap-y-2xs typography-paragraph-small whitespace-nowrap text-foreground-muted"
		>
			{#if hasStats}
				<span class="flex items-center gap-xs">
					{#if sizeLabel}
						<span>{sizeLabel}</span>
					{/if}
					{#if sizeLabel && lines !== null}
						<Separator variant="dot" />
					{/if}
					{#if lines !== null}
						<span>{lines.toLocaleString("en")} {plural(lines, "line", "lines")}</span>
					{/if}
					{#if timeLabel}
						{#if sizeLabel || lines !== null}
							<Separator variant="dot" />
						{/if}
						<span>{timeLabel}</span>
					{/if}
				</span>
			{/if}
			{#if language && languageColor}
				<span class="flex items-center gap-xs text-foreground-default">
					<ColorBall color={languageColor} />
					{language}
				</span>
			{/if}
			{#if repo}
				<RefChip
					ref={repo.ref}
					href={resolve(
						`/${repo.ownerHandle}/${repo.repoName}/tree/${encodeURIComponent(repo.ref)}` as "/"
					)}
				/>
			{/if}
		</div>

		{#if kind !== "submodule"}
			<div class="ms-auto flex shrink-0 items-center gap-xs">
				{#if hasRenderedView(kind)}
					<SegmentedControl bind:value={view} label="View">
						<Segment value="code" size="small" icon={CodeXml} title="View source" />
						<Segment value="rendered" size="small" icon={Eye} title="View rendered" />
					</SegmentedControl>
				{/if}
				<ButtonGroup>
					<!-- desktop has cmd/ctrl+f, which the finder already intercepts -->
					{#if onsearch && view === "code"}
						<Button
							class="md:hidden"
							size="small"
							title="Find in file"
							aria-label="Find in file"
							icon={Search}
							onclick={onsearch}
						/>
					{/if}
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
						href={downloadHref}
						download={fileName}
						title="Download"
						aria-label="Download"
						icon={Download}
						class="max-md:hidden"
					/>
					<Button
						size="small"
						href={rawHref}
						target="_blank"
						title="Open raw file"
						aria-label="Open raw file"
						icon={ExternalLink}
						iconSide="right"
						class="max-md:hidden"
					/>
					{#if historyHref}
						<Button
							size="small"
							href={historyHref}
							title="File history"
							aria-label="File history"
							icon={History}
						/>
					{/if}
					<!-- narrow screens have no room for download and raw, so they join the toggles -->
					<MoreMenu label="More file options" size="small" buttonVariant="default">
						{#if showBlameToggle}
							<Toggle
								bind:checked={blame}
								aria-busy={blameLoading}
								title={blameError ?? undefined}
								layout="block"
								class="min-h-8 px-xs"
							>
								{blameLoading ? "Blame…" : "Blame"}
							</Toggle>
						{/if}
						{#if showWrapToggle}
							<Toggle bind:checked={wrap} layout="block" class="min-h-8 px-xs">
								Wrap lines
							</Toggle>
						{/if}
						{#if showBlameToggle || showWrapToggle}
							<Separator class="md:hidden" />
						{/if}
						<DropdownItem
							href={downloadHref}
							download={fileName}
							icon={Download}
							class="md:hidden"
						>
							Download
						</DropdownItem>
						<DropdownItem
							href={rawHref}
							target="_blank"
							icon={ExternalLink}
							class="md:hidden"
						>
							Open raw file
						</DropdownItem>
						<CopyMenuItem value={path} label="Copy path" />
					</MoreMenu>
				</ButtonGroup>
			</div>
		{/if}
	</div>
</div>
