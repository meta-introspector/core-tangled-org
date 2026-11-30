<script lang="ts">
	import Grid from "$icon/grid";
	import ListIcon from "$icon/list";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import { listView, showListView } from "#lib/components/profile/listView.svelte.ts";
</script>

<SegmentedControl value={listView.current} label="Layout">
	<Segment
		value="cards"
		size="small"
		icon={Grid}
		aria-label="Cards view"
		title="Cards view"
		onclick={() => showListView("cards")}
	/>
	<Segment
		value="list"
		size="small"
		icon={ListIcon}
		aria-label="List view"
		title="List view"
		onclick={() => showListView("list")}
	/>
</SegmentedControl>
