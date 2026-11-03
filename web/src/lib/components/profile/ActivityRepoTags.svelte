<script lang="ts" generics="T">
	import type { Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";

	let {
		items,
		key,
		tag
	}: {
		items: T[];
		key: (item: T) => string;
		tag: Snippet<[T]>;
	} = $props();

	let visible = $state(Infinity);
	const hidden = $derived(Math.max(0, items.length - visible));

	const fit: Attachment<HTMLElement> = (node) => {
		void items.length;
		const measure = () => {
			const tags = [...node.querySelectorAll<HTMLElement>(":scope > [data-tag]")];
			const more = node.querySelector<HTMLElement>(":scope > [data-more]");
			const gap = parseFloat(getComputedStyle(node).columnGap) || 0;
			const room = node.clientWidth;
			node.style.setProperty("--more-room", `${gap + (more?.offsetWidth ?? 0)}px`);
			let used = 0;
			let count = 0;
			for (const [index, element] of tags.entries()) {
				const next = used + (count > 0 ? gap : 0) + element.offsetWidth;
				const reserve = index < tags.length - 1 ? gap + (more?.offsetWidth ?? 0) : 0;
				if (count > 0 && next + reserve > room) break;
				used = next;
				count += 1;
			}
			visible = count;
		};
		const observer = new ResizeObserver(measure);
		observer.observe(node);
		measure();
		return () => observer.disconnect();
	};
</script>

<span
	{@attach fit}
	class="pointer-events-none relative flex min-h-7 min-w-0 flex-1 items-center gap-2xs overflow-hidden"
>
	{#each items as item, index (key(item))}
		{@const shown = index < visible}
		<span
			data-tag
			aria-hidden={shown ? undefined : "true"}
			inert={!shown}
			class="flex max-w-[calc(100%-var(--more-room,0px))] min-w-0 shrink-0 {shown
				? ''
				: 'pointer-events-none absolute opacity-0'}"
		>
			{@render tag(item)}
		</span>
	{/each}
	<span
		data-more
		aria-hidden={hidden > 0 ? undefined : "true"}
		class="shrink-0 rounded-full bg-background-emphasis px-xs py-3xs typography-paragraph-small text-foreground-inverted tabular-nums dark:bg-background-muted dark:text-foreground-default {hidden >
		0
			? ''
			: 'pointer-events-none invisible absolute'}"
	>
		{hidden || items.length} more<span class="sr-only"> repositories</span>
	</span>
</span>
