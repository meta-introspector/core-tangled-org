<script lang="ts">
	import { resolve } from "$app/paths";
	import ChevronDown from "$icon/chevron-down";
	import ChevronUp from "$icon/chevron-up";
	import Eye from "$icon/eye";
	import type {
		Chunk,
		FileResult
	} from "$lib/api/lexicons/types/org/tangled/temp/search/searchCode";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK,
		languageForPath
	} from "$lib/components/repo/languageColors";
	import Button from "$lib/components/ui/Button.svelte";
	import ColorBall from "$lib/components/ui/ColorBall.svelte";
	import FileCardHeader from "$lib/components/repo/FileCardHeader.svelte";
	import { chunkLines } from "$lib/components/search/chunks";

	// rest of the chunks go behind a "show more" disclosure
	const VISIBLE_CHUNKS = 3;

	let { result }: { result: FileResult } = $props();

	const chunks = $derived(result.chunks ?? []);
	const hasChunks = $derived(chunks.length > 0);

	let open = $state(true);
	let showAll = $state(false);

	const pathSpans = $derived(
		chunkLines({ content: result.path, lineStart: 1, highlights: result.ranges ?? [] })[0].spans
	);

	const filePath = $derived(
		`/${result.repo.owner.handle}/${result.repo.slug}/blob/${encodeURIComponent(result.commit)}/${result.path}`
	);
	const fileHref = $derived(resolve(filePath as "/"));
	const lineHref = (num: number) => resolve(`${filePath}#L${num}` as "/");

	const visible = $derived(chunks.slice(0, VISIBLE_CHUNKS));
	const hidden = $derived(chunks.slice(VISIBLE_CHUNKS));
	const hiddenMatches = $derived(hidden.reduce((n, c) => n + (c.highlights?.length ?? 0), 0));

	const languageColor = (lang?: string | null, path?: string) => {
		if (lang && LANGUAGE_COLORS[lang]) return LANGUAGE_COLORS[lang];
		if (lang) {
			const lower = lang.toLowerCase();
			const entry = Object.entries(LANGUAGE_COLORS).find(([k]) => k.toLowerCase() === lower);
			if (entry) return entry[1];
		}
		const guessed = path ? languageForPath(path) : null;
		if (guessed && LANGUAGE_COLORS[guessed]) return LANGUAGE_COLORS[guessed];
		return LANGUAGE_COLOR_FALLBACK;
	};
</script>

<div class="overflow-hidden rounded-sm">
	<FileCardHeader
		{open}
		collapsible={hasChunks}
		onToggle={hasChunks ? () => (open = !open) : undefined}
	>
		{#snippet title()}
			<span class="truncate typography-monospace-small text-foreground-default">
				{#each pathSpans as span, i (i)}
					{#if span.match}
						<mark
							class="rounded-xs bg-background-highlight font-medium text-foreground-default"
							>{span.text}</mark
						>
					{:else}
						<span>{span.text}</span>
					{/if}
				{/each}
			</span>
		{/snippet}

		{#snippet actions()}
			{#if result.language}
				<span class="flex items-center gap-1.5 text-xs text-foreground-subtle">
					<ColorBall color={languageColor(result.language, result.path)} />
					{result.language}
				</span>
			{/if}
			<Button
				href={fileHref as "/"}
				variant="ghost"
				size="small"
				icon={Eye}
				class="hidden md:inline-flex"
				onclick={(e) => e.stopPropagation()}
			>
				View file
			</Button>
		{/snippet}
	</FileCardHeader>

	{#if hasChunks && open}
		<div
			class="overflow-x-auto rounded-b-sm border-x border-b border-border-default bg-background-default"
		>
			<table class="w-full border-collapse font-mono text-sm leading-relaxed">
				<tbody>
					{#each visible as chunk, i (chunk.lineStart)}
						{#if i > 0}
							{@render gapRow()}
						{/if}
						{@render chunkRows(chunk)}
					{/each}

					{#if showAll}
						{#each hidden as chunk (chunk.lineStart)}
							{@render gapRow()}
							{@render chunkRows(chunk)}
						{/each}
					{/if}

					{#if hidden.length > 0}
						<tr class="border-t border-border-default bg-background-default">
							<td colspan={2} class="p-0">
								<button
									type="button"
									class="flex w-full cursor-pointer items-center justify-center gap-1.5 px-3 py-1.5 text-xs text-foreground-subtle transition-colors hover:bg-background-subtle hover:text-foreground-default"
									onclick={() => (showAll = !showAll)}
								>
									{#if showAll}
										<ChevronUp class="size-3.5" aria-hidden="true" />
										<span>Show less</span>
									{:else}
										<ChevronDown class="size-3.5" aria-hidden="true" />
										<span
											>Show {hiddenMatches} more {hiddenMatches === 1
												? "match"
												: "matches"}</span
										>
									{/if}
								</button>
							</td>
						</tr>
					{/if}
				</tbody>
			</table>
		</div>
	{/if}
</div>

{#snippet gapRow()}
	<tr class="border-y border-border-default bg-background-inset select-none">
		<td
			class="w-1 border-r border-border-default bg-background-default px-2.5 py-0.5 text-center font-mono text-xs text-foreground-placeholder"
		>
			···
		</td>
		<td class="px-3 py-0.5 font-mono text-xs text-foreground-placeholder"> ··· </td>
	</tr>
{/snippet}

{#snippet chunkRows(chunk: Chunk)}
	{@const lines = chunkLines(chunk)}
	{#each lines as line (line.num)}
		<tr class="hover:bg-background-subtle">
			<td
				class="w-1 border-r border-border-default bg-background-default px-2.5 py-0.5 text-right font-mono text-sm text-foreground-placeholder select-none"
			>
				<a
					href={lineHref(line.num)}
					class="text-inherit no-underline hover:text-foreground-default"
				>
					{line.num}
				</a>
			</td>
			<td class="px-3 py-0.5 font-mono text-sm whitespace-pre text-foreground-default">
				{#each line.spans as span, i (i)}
					{#if span.match}
						<mark
							class="rounded-xs bg-background-highlight font-medium text-foreground-default"
							>{span.text}</mark
						>
					{:else}
						<span>{span.text}</span>
					{/if}
				{/each}
			</td>
		</tr>
	{/each}
{/snippet}
