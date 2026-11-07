<script module lang="ts">
	import type { TabDef } from "#lib/components/ui/Tabs.svelte";

	export type SettingsNavItem = TabDef;
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import ChevronDown from "$icon/chevron-down";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import Tabs from "#lib/components/ui/Tabs.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";

	interface Props {
		items: SettingsNavItem[];
		active: string;
		label?: string;
	}

	let { items, active, label = "Settings" }: Props = $props();

	const current = $derived(items.find((i) => i.id === active));
	const ActiveGlyph = $derived(current?.icon);
</script>

<!-- on phones the sections sit in a menu of real links, so each one can open in a new tab -->
<div class="flex w-full flex-col gap-md md:hidden">
	<Dropdown
		variant="button"
		label={current ? `${label}: ${current.label}` : label}
		matchTriggerWidth
		class="w-full"
		triggerClass="w-full justify-start"
	>
		{#snippet trigger()}
			{#if ActiveGlyph}
				<ActiveGlyph class="size-3.5 shrink-0" aria-hidden="true" />
			{/if}
			<span class="min-w-0 flex-1 truncate text-left">{current?.label ?? label}</span>
			<ChevronDown class="size-3.5 shrink-0 text-foreground-muted" aria-hidden="true" />
		{/snippet}
		{#each items as item (item.id)}
			<DropdownItem
				href={resolve(item.href as "/")}
				icon={item.icon}
				class={item.id === active ? "bg-background-inset" : undefined}
			>
				{item.label}
			</DropdownItem>
		{/each}
	</Dropdown>
	<Separator />
</div>

<Tabs
	tabs={items}
	{active}
	{label}
	vertical
	class="hidden shrink-0 bg-background-navigation-frame p-xs md:flex md:w-44 md:self-stretch md:border-r md:border-border-default"
/>
