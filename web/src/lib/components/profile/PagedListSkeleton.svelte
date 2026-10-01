<script lang="ts">
	import type { Snippet } from "svelte";
	import Bones, { type BonesCapture } from "$lib/components/ui/Bones.svelte";
	import Section from "$lib/components/ui/Section.svelte";
	import { pagedListClass } from "$lib/components/profile/PagedList.svelte";

	interface Props {
		title: string;
		rowCapture: BonesCapture;
		rows: number;
		header?: Snippet;
	}

	let { title, rowCapture, rows, header }: Props = $props();
</script>

<!-- the same section and rows PagedList shows while paging, so the first load matches -->
<Section {title} empty={false} emptyMessage="" listClass={pagedListClass} {header}>
	<Bones capture={rowCapture} repeat={rows} class="contents" />
</Section>
