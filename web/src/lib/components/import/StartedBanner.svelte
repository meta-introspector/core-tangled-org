<script lang="ts">
	import Lock from "$icon/lock";
	import Cross from "$icon/cross";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		private?: boolean;
		onDismiss: () => void;
	}

	let { private: hidden = false, onDismiss }: Props = $props();
</script>

<div
	class="flex items-center justify-between gap-sm rounded-md bg-background-inset p-sm typography-paragraph-small"
>
	<div class="flex items-start gap-xs">
		{#if hidden}
			<Lock class="size-4 shrink-0" aria-hidden="true" />
		{/if}
		<p data-testid="migrationStartedText">
			Migration started. {#if hidden}Private repositories stay private on Tangled.
			{/if}You can close this page and come back to check progress.
		</p>
	</div>
	<Button
		variant="ghost"
		size="mini"
		square
		icon={Cross}
		aria-label="Dismiss"
		class="shrink-0"
		onclick={onDismiss}
	/>
</div>
