<script lang="ts">
	import Button from "$lib/components/ui/Button.svelte";
	import Save from "$icon/save";
	import RotateCcw from "$icon/rotate-ccw";

	interface Props {
		dirty: boolean;
		saving?: boolean;
		onreset?: () => void;
		onsave?: () => void;
	}

	let { dirty, saving = false, onreset, onsave }: Props = $props();
</script>

<div class="flex shrink-0 items-center gap-md">
	{#if dirty}
		<Button icon={RotateCcw} onclick={onreset}>Reset</Button>
		<span class="typography-paragraph-regular text-foreground-muted">Unsaved changes</span>
	{/if}
	<Button
		variant="primary"
		icon={Save}
		disabled={!dirty || saving}
		loading={saving}
		onclick={onsave}>Save</Button
	>
</div>
