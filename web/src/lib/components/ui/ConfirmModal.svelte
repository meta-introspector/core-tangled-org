<script lang="ts">
	import Modal from "$lib/components/ui/Modal.svelte";
	import Button from "$lib/components/ui/Button.svelte";

	interface Props {
		open?: boolean;
		title: string;
		description?: string;
		confirmLabel: string;
		cancelLabel?: string;
		loading?: boolean;
		onconfirm: () => void;
	}

	let {
		open = $bindable(false),
		title,
		description,
		confirmLabel,
		cancelLabel = "Cancel",
		loading = false,
		onconfirm
	}: Props = $props();
</script>

{#snippet footer()}
	<Button class="flex-1" disabled={loading} onclick={() => (open = false)}>
		{cancelLabel}
	</Button>
	<Button variant="danger" class="flex-1" {loading} onclick={onconfirm}>
		{confirmLabel}
	</Button>
{/snippet}

<Modal bind:open {title} {description} {footer}></Modal>
