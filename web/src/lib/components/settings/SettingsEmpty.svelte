<script lang="ts">
	interface Props {
		message: string;
	}

	let { message }: Props = $props();
</script>

<div
	class="flex w-full items-center justify-center rounded-sm border border-border-default px-md py-sm typography-paragraph-regular text-foreground-muted"
>
	{message}
</div>
