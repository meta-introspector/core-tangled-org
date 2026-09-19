<script lang="ts">
	import Ellipsis from "$icon/ellipsis";

	interface Props {
		expanded: boolean;
		onclick: () => void;
		class?: string;
	}

	let { expanded, onclick, class: className }: Props = $props();
</script>

<button
	type="button"
	class="{className} shrink-0 cursor-pointer rounded-sm bg-background-inset px-2xs text-foreground-default hover:bg-background-muted"
	aria-expanded={expanded}
	aria-label="Toggle commit body"
	{onclick}
>
	<Ellipsis class="size-3.5" aria-hidden="true" />
</button>
