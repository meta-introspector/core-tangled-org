<script lang="ts">
	import Ellipsis from "$icon/ellipsis";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		expanded: boolean;
		signOffOnly?: boolean;
		onclick: () => void;
		class?: string;
	}

	let { expanded, signOffOnly = false, onclick, class: className }: Props = $props();
</script>

<Button
	variant="ghost"
	size="small"
	icon={Ellipsis}
	aria-expanded={expanded}
	aria-label="Toggle commit body"
	class="h-5 min-h-5 w-6 shrink-0 rounded-full {signOffOnly
		? 'text-foreground-subtle/75'
		: 'text-foreground-default'} hover:bg-background-muted hover:text-foreground-default aria-expanded:bg-background-muted aria-expanded:text-foreground-default {className ??
		''}"
	{onclick}
/>
