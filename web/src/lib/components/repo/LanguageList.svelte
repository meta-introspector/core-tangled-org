<script lang="ts">
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import type { LanguageSlice } from "#lib/components/repo/types.ts";

	interface Props {
		languages: LanguageSlice[];
		limit?: number;
	}

	let { languages, limit = 5 }: Props = $props();

	const visible = $derived(languages.slice(0, limit));
	const hidden = $derived(languages.slice(limit));
	const hiddenShare = $derived(hidden.reduce((sum, language) => sum + language.share, 0));
	const hiddenPercentage = $derived(
		hidden.reduce((sum, language) => sum + language.percentage, 0)
	);
	const hiddenLabel = $derived(
		hidden.length === 1 ? "1 more language" : `${hidden.length} more languages`
	);
	const colorFor = (name: string) => LANGUAGE_COLORS[name] ?? LANGUAGE_COLOR_FALLBACK;
	const percentLabel = (share: number, percentage: number) =>
		share < 1 ? "<1" : String(percentage);
</script>

{#snippet row(name: string, color: string, share: number, percentage: number, muted = false)}
	<li class="tngl-language-row flex flex-col gap-2xs">
		<div class="flex items-center gap-xs typography-paragraph-small">
			<ColorBall {color} class="size-2.5" />
			<span
				class={[
					"min-w-0 flex-1 truncate",
					muted ? "text-foreground-muted" : "text-foreground-default"
				]}>{name}</span
			>
			<span class="text-foreground-subtle tabular-nums"
				>{percentLabel(share, percentage)}%</span
			>
		</div>
		<div class="h-1 overflow-hidden rounded-full bg-background-inset" aria-hidden="true">
			<div
				class="h-full rounded-full"
				style:background-color={color}
				style:width={`max(${share}%, 2px)`}
			></div>
		</div>
	</li>
{/snippet}

<ul class="flex flex-col gap-sm">
	{#each visible as language (language.name)}
		{@render row(language.name, colorFor(language.name), language.share, language.percentage)}
	{/each}
	{#if hidden.length > 0}
		{@render row(hiddenLabel, LANGUAGE_COLOR_FALLBACK, hiddenShare, hiddenPercentage, true)}
	{/if}
</ul>
