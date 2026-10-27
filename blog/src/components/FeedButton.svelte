<script lang="ts">
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Rss from "~icons/lucide/rss";

	let { value }: { value: string } = $props();
</script>

<CopyButton
	{value}
	href="/feed.xml"
	icon={Rss}
	label="Feed"
	aria-label="Copy feed link"
	showLabel
	class="shrink-0"
/>
