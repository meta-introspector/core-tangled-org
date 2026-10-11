<script lang="ts">
	import X from "$icon/x";

	interface Props {
		onDismiss: () => void;
		note?: string;
	}

	let {
		onDismiss,
		note = "If you want to check on the progression, you can come back to this page whenever you want."
	}: Props = $props();
</script>

<div
	class="flex items-start justify-between gap-sm rounded-md bg-background-inset p-sm typography-paragraph-small"
>
	<div class="flex flex-col gap-3xs">
		<p data-testid="migrationStartedText">
			Repository migration has successfully started. You can now close this page.
		</p>
		<p class="text-foreground-muted">{note}</p>
	</div>
	<button type="button" class="shrink-0 cursor-pointer" aria-label="Dismiss" onclick={onDismiss}>
		<X class="size-4" aria-hidden="true" />
	</button>
</div>
