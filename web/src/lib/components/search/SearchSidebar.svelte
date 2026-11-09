<script lang="ts">
	import type { Snippet } from "svelte";
	import CodeXml from "$icon/code-xml";
	import ListFilter from "$icon/list-filter";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import QueryToken from "#lib/components/search/QueryToken.svelte";
	import SearchTabs, { searchUrl } from "#lib/components/search/SearchTabs.svelte";
	import { POPULAR_LANGUAGES } from "#lib/repoQuery.ts";
	import { quoteValue } from "#lib/ticketQuery.ts";

	interface Props {
		query: string;
		active: string;
		class?: string;
		/** tab-specific result metadata, rendered under the filters */
		children?: Snippet;
	}

	let { query, active, class: className, children }: Props = $props();

	const languageKey = $derived(active === "code" ? "lang" : "language");

	const withLang = (lang: string) => {
		const token = `${languageKey}:${quoteValue(lang)}`;
		return query.split(/\s+/).includes(token) ? query.trim() : `${token} ${query}`.trim();
	};
	const langColor = (lang: string) => LANGUAGE_COLORS[lang] ?? LANGUAGE_COLOR_FALLBACK;
</script>

<div class={["flex flex-col gap-xl md:sticky md:top-2 md:self-start", className]}>
	<div>
		<h2
			class="mb-sm flex items-center gap-xs typography-paragraph-small font-semibold text-foreground-muted"
		>
			<ListFilter class="size-3.5 shrink-0" aria-hidden="true" />
			Filter by
		</h2>
		<SearchTabs {query} {active} />
	</div>

	<div>
		<h2
			class="mb-sm flex items-center gap-xs typography-paragraph-small font-semibold text-foreground-muted"
		>
			<CodeXml class="size-3.5 shrink-0" aria-hidden="true" />
			Languages
		</h2>
		<div class="flex flex-wrap gap-xs">
			{#each POPULAR_LANGUAGES as lang (lang)}
				<Tag href={searchUrl(active, withLang(lang))} size="regular" class="gap-xs">
					<ColorBall color={langColor(lang)} class="size-2.5" />
					<span>{lang}</span>
				</Tag>
			{/each}
		</div>
		<p class="mt-sm typography-paragraph-small text-foreground-subtle">
			Selecting a language adds <QueryToken>{languageKey}:Rust</QueryToken> to your search.
		</p>
	</div>

	{@render children?.()}
</div>
