<script lang="ts">
	import EllipsisVertical from "$icon/ellipsis-vertical";
	import Dropdown, { type DropdownProps } from "$lib/components/ui/Dropdown.svelte";

	type Props = Omit<DropdownProps, "trigger" | "variant" | "label"> & { label: string };

	let {
		label,
		align = "right",
		buttonVariant = "ghost",
		menuClass = "min-w-48",
		children,
		...rest
	}: Props = $props();
</script>

<Dropdown variant="button" {label} {align} {buttonVariant} {menuClass} {...rest}>
	{#snippet trigger()}
		<EllipsisVertical class="size-3.5" />
	{/snippet}
	{@render children()}
</Dropdown>
