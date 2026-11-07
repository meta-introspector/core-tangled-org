<script lang="ts">
	import Ellipsis from "$icon/ellipsis";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		expanded: boolean;
		onclick: () => void;
		class?: string;
	}

	let { expanded, onclick, class: className }: Props = $props();
</script>

<Button
	variant="ghost"
	size="small"
	icon={Ellipsis}
	aria-expanded={expanded}
	aria-label="Toggle commit body"
	class="-my-0.5 h-6 min-h-6 min-w-6 shrink-0 rounded-full {className ?? ''}"
	{onclick}
/>
