<script lang="ts">
	import X from "$icon/x";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		onDismiss: () => void;
	}

	let { onDismiss }: Props = $props();
</script>

<div
	class="flex items-center justify-between gap-sm rounded-md bg-background-inset p-sm typography-paragraph-small"
>
	<p data-testid="migrationStartedText">
		Migration started. You can close this page and come back to check progress.
	</p>
	<Button
		variant="ghost"
		size="mini"
		square
		icon={X}
		aria-label="Dismiss"
		class="shrink-0"
		onclick={onDismiss}
	/>
</div>
