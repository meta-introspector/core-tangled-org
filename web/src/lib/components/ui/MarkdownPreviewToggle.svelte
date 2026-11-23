<script lang="ts">
	import Eye from "$icon/eye";
	import Toggle from "#lib/components/ui/Toggle.svelte";

	interface Props {
		checked?: boolean;
		disabled?: boolean;
		tabindex?: number;
	}

	let { checked = $bindable(false), disabled = false, tabindex }: Props = $props();

	const id = $props.id();
</script>

<div class="flex shrink-0 items-center gap-xs">
	<label for={id} class="flex items-center gap-1.5 typography-paragraph-regular">
		<Eye class="size-3.5 shrink-0" aria-hidden="true" />
		<span class="max-sm:sr-only">Preview</span>
	</label>
	<Toggle {id} bind:checked {disabled} {tabindex} />
</div>
