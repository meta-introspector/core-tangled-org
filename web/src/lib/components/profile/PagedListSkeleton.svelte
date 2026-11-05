<script lang="ts">
	import type { Snippet } from "svelte";
	import { Skeleton } from "skullet/svelte";
	import Section from "#lib/components/ui/Section.svelte";
	import ListViewSwitch from "#lib/components/profile/ListViewSwitch.svelte";
	import { listView } from "#lib/components/profile/listView.svelte.ts";
	import { pagedListClass, switchableListClass } from "#lib/components/profile/PagedList.svelte";

	interface Props {
		title?: string;
		row: Snippet;
		rows: number;
		header?: Snippet;
		switchable?: boolean;
	}

	let { title, row, rows, header, switchable = false }: Props = $props();
</script>

{#snippet actions()}
	<ListViewSwitch />
{/snippet}

<Section
	{title}
	empty={false}
	emptyMessage=""
	listClass={switchable ? switchableListClass[listView.current] : pagedListClass}
	actions={switchable ? actions : undefined}
	{header}
>
	{#each Array(rows).keys() as index (index)}
		<Skeleton loading>{@render row()}</Skeleton>
	{/each}
</Section>
