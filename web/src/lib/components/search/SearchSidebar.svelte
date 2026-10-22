<script lang="ts">
	import type { Snippet } from "svelte";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import SearchTabs from "#lib/components/search/SearchTabs.svelte";
	import { POPULAR_LANGUAGES } from "#lib/repoQuery.ts";
	import { quoteValue } from "#lib/ticketQuery.ts";

	interface Props {
		query: string;
		active: string;
		/** tab-specific result metadata, rendered under the filters */
		children?: Snippet;
	}

	let { query = $bindable(), active, children }: Props = $props();

	const languageKey = $derived(active === "code" ? "lang" : "language");

	const addLang = (lang: string) => {
		const token = `${languageKey}:${quoteValue(lang)}`;
		if (!query.split(/\s+/).includes(token)) query = `${token} ${query}`.trim();
	};
	const langColor = (lang: string) => LANGUAGE_COLORS[lang] ?? LANGUAGE_COLOR_FALLBACK;
</script>

<div class="col-span-1 hidden md:sticky md:top-2 md:block md:self-start">
	<div class="flex flex-col gap-xl px-xs md:px-none">
		<div>
			<h3 class="mb-sm typography-paragraph-small font-semibold text-foreground-muted">
				Filter by
			</h3>
			<SearchTabs {query} {active} />
		</div>

		<div>
			<h3 class="mb-sm typography-paragraph-small font-semibold text-foreground-muted">
				Languages
			</h3>
			<div class="flex flex-wrap gap-xs">
				{#each POPULAR_LANGUAGES as lang (lang)}
					<button
						type="button"
						onclick={() => addLang(lang)}
						class="flex w-fit shrink-0 items-center gap-xs rounded-md border border-border-default bg-background-default px-xs py-2xs typography-paragraph-regular text-foreground-default transition-colors hover:bg-background-subtle"
					>
						<ColorBall color={langColor(lang)} class="size-2.5" />
						<span>{lang}</span>
					</button>
				{/each}
			</div>
			<p class="mt-sm typography-paragraph-small text-foreground-subtle">
				Click a language to add it to your query, then search. You can also type
				<code
					class="rounded-md bg-background-inset px-2xs py-3xs typography-monospace-small"
					>{languageKey}:name</code
				>
				into the search bar yourself.
			</p>
		</div>

		{@render children?.()}
	</div>
</div>
