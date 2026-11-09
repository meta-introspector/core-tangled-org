<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import Bones, { type BonesCapture } from "#lib/components/ui/Bones.svelte";
	import Section from "#lib/components/ui/Section.svelte";
	import ListViewSwitch from "#lib/components/profile/ListViewSwitch.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { pagedListClass, switchableListClass } from "#lib/components/profile/PagedList.svelte";

	interface Props {
		title?: string;
		icon?: Component<SvelteHTMLElements["svg"]>;
		rowCapture: BonesCapture;
		rows: number;
		header?: Snippet;
		switchable?: boolean;
		listClass?: string;
	}

	let { title, icon, rowCapture, rows, header, switchable = false, listClass }: Props = $props();
</script>

{#snippet actions()}
	<ListViewSwitch />
{/snippet}

{#snippet iconHeader()}
	{@const Icon = icon!}
	<h2 class="flex items-center gap-xs px-xs pb-md typography-paragraph-large font-medium">
		<Icon class="size-4 shrink-0" aria-hidden="true" />
		{title}
	</h2>
	{@render header?.()}
{/snippet}

<!-- the same section and rows PagedList shows while paging, so the first load matches -->
<Section
	title={icon && !switchable ? undefined : title}
	empty={false}
	emptyMessage=""
	listClass={listClass ?? (switchable ? switchableListClass[listView.current] : pagedListClass)}
	actions={switchable ? actions : undefined}
	header={icon && !switchable ? iconHeader : header}
>
	<Bones capture={rowCapture} repeat={rows} class="contents" />
</Section>
