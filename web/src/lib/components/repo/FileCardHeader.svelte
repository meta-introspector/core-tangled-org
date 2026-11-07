<script lang="ts">
	import type { Snippet } from "svelte";
	import ChevronDown from "$icon/chevron-down";
	import ChevronRight from "$icon/chevron-right";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		open?: boolean;
		collapsible?: boolean;
		spacer?: boolean;
		onToggle?: () => void;
		class?: string;
		title: Snippet;
		actions?: Snippet;
	}

	let {
		open = true,
		collapsible = true,
		spacer = false,
		onToggle,
		class: className = "",
		title,
		actions
	}: Props = $props();

	const isInteractive = $derived(collapsible && onToggle != null);
	const titleClass =
		"flex min-w-0 flex-1 items-center gap-xs overflow-hidden px-2.5 py-xs text-left text-foreground-default";
</script>

<div
	class={[
		"flex justify-between rounded-t-md border border-border-default bg-background-default",
		(!open || !collapsible) && "rounded-b-md",
		className
	]}
>
	<!-- only the chevron collapses, so the path beside it stays selectable text -->
	<div class={titleClass}>
		{#if isInteractive}
			<Button
				variant="ghost"
				size="small"
				icon={open ? ChevronDown : ChevronRight}
				aria-label={open ? "Collapse file" : "Expand file"}
				aria-expanded={open}
				onclick={onToggle}
				class="-mx-1.5 -my-1 text-foreground-subtle"
			/>
		{:else if spacer}
			<span class="size-3.5 shrink-0" aria-hidden="true"></span>
		{/if}
		{@render title()}
	</div>

	{#if actions}
		<div class="flex shrink-0 items-center gap-xs pr-1.5">
			{@render actions()}
		</div>
	{/if}
</div>
