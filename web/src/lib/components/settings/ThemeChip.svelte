<script lang="ts">
	import { themeSwatch, type Preset } from "#lib/theme.ts";

	interface Props {
		theme: Preset;
	}

	let { theme }: Props = $props();

	const swatch = $derived(themeSwatch(theme));
</script>

<span
	class="inline-flex h-4.5 shrink-0 items-center gap-0.75 rounded-sm px-1 typography-paragraph-small leading-none font-medium edge-ring"
	style="background-color: {swatch.background}; color: {swatch.text}"
	aria-hidden="true"
>
	Aa
	<span class="size-1.5 rounded-full" style="background-color: {swatch.accent}"></span>
</span>
