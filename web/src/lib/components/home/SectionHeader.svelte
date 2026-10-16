<script module lang="ts">
	import { tv } from "tailwind-variants";

	const sectionHeader = tv({
		slots: {
			root: "mx-auto mb-4xl flex max-w-wide flex-col items-center text-center md:mb-5xl",
			stickers: "mb-lg flex items-center",
			heading: "text-4xl font-bold text-balance text-foreground-default md:text-5xl",
			subtitle: "block text-foreground-subtle"
		}
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		title: string;
		subtitle: string;
		stickers: Snippet;
		class?: string;
		stickersClass?: string;
		headingClass?: string;
		subtitleClass?: string;
	}

	let {
		title,
		subtitle,
		stickers,
		class: className = "",
		stickersClass = "",
		headingClass = "",
		subtitleClass = ""
	}: Props = $props();

	const slots = sectionHeader();
</script>

<header class={slots.root({ class: className })}>
	<div class={slots.stickers({ class: stickersClass })} aria-hidden="true">
		{@render stickers()}
	</div>
	<h2 class={slots.heading({ class: headingClass })}>
		{title}
		<span class={slots.subtitle({ class: subtitleClass })}>{subtitle}</span>
	</h2>
</header>
