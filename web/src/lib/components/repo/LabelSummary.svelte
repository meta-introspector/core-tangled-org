<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const labelChip = tv({
		base: "flex min-w-0 items-center gap-xs rounded-md border border-border-default bg-background-default px-xs py-0.75",
		variants: {
			link: { true: "hover:bg-background-subtle hover:no-underline" }
		}
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import LabelPlus from "$icon/label-plus";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import Link from "#lib/components/ui/Link.svelte";
	import { formatCount, plural } from "#lib/format.ts";
	import type { Label } from "#lib/components/repo/LabelPanel.svelte";

	interface Props {
		labels: Label[];
		addable?: boolean;
		trigger: Snippet<[face: Snippet]>;
	}

	let { labels, addable = false, trigger }: Props = $props();

	const id = $props.id();
	const scope = `label-summary-${id.replace(/[^a-zA-Z0-9_-]/g, "")}`;
	const addIcon =
		"flex size-7 shrink-0 items-center justify-center rounded-md text-foreground-muted group-hover/labels:bg-background-subtle group-hover/labels:text-foreground-default";

	let threshold = $state<number>();

	const measureRow: Attachment<HTMLElement> = (node) => {
		let live = true;
		void document.fonts.ready.then(() => {
			if (live) threshold = Math.ceil(node.scrollWidth);
		});
		return () => {
			live = false;
		};
	};

	const rule = $derived(
		threshold === undefined
			? ""
			: `@container (min-width: ${threshold}px) { .${scope} [data-fit="dots"] { display: none } .${scope} [data-fit="all"] { display: flex } }`
	);
</script>

{#snippet labelFace(label: Label)}
	<ColorBall color={label.color} />
	<span class="typography-paragraph-regular">{label.name}</span>
{/snippet}

{#snippet face()}
	<span
		data-fit="dots"
		class={labelChip({ class: "whitespace-nowrap group-hover/labels:bg-background-subtle" })}
	>
		<span class="flex items-center -space-x-0.5">
			{#each labels as label (label.key)}
				<ColorBall color={label.color} class="ring-1 ring-background-default" />
			{/each}
		</span>
		<span class="typography-paragraph-regular">
			{formatCount(labels.length)}<span class="hidden @[8rem]:inline"
				>{` ${plural(labels.length, "label", "labels")}`}</span
			>
		</span>
	</span>
	{#if addable}
		<span data-fit="all" class="hidden {addIcon}">
			<LabelPlus class="size-3.5" aria-hidden="true" />
		</span>
	{/if}
{/snippet}

<svelte:head>
	{#if rule}
		<svelte:element this={"style"}>{rule}</svelte:element>
	{/if}
</svelte:head>

<span class="{scope} flex min-w-0 items-center gap-xs">
	<span data-fit="all" class="hidden items-center gap-2xs">
		{#each labels as label (label.key)}
			{#if label.href}
				<Link
					href={label.href}
					variant="inherit"
					class={labelChip({ link: true, class: "whitespace-nowrap" })}
				>
					{@render labelFace(label)}
				</Link>
			{:else}
				<span class={labelChip({ class: "whitespace-nowrap" })}
					>{@render labelFace(label)}</span
				>
			{/if}
		{/each}
	</span>
	{@render trigger(face)}
</span>

{#key `${addable}:${labels.map((label) => label.name).join()}`}
	<span
		{@attach measureRow}
		aria-hidden="true"
		class="invisible fixed top-0 left-0 flex w-max gap-2xs"
	>
		{#each labels as label (label.key)}
			<span class={labelChip({ class: "whitespace-nowrap" })}>{@render labelFace(label)}</span
			>
		{/each}
		{#if addable}
			<span class={addIcon}></span>
		{/if}
	</span>
{/key}
