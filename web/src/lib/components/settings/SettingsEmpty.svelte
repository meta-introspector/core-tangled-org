<script lang="ts">
	interface Props {
		message: string;
	}

	let { message }: Props = $props();
</script>

<!-- the settings screens use a short, one-row card, not the italic EmptyState
     component. That component has more height and is in other parts of the app. -->
<div
	class="flex w-full items-center justify-center rounded-sm border border-border-default px-4 py-3 typography-paragraph-regular text-foreground-muted"
>
	{message}
</div>
