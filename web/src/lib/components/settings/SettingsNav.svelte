<script module lang="ts">
	import type { TabDef } from "$lib/components/ui/Tabs.svelte";

	export type SettingsNavItem = TabDef;
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { routePath } from "$lib/routes";
	import Select from "$lib/components/ui/Select.svelte";
	import Tabs from "$lib/components/ui/Tabs.svelte";

	interface Props {
		items: SettingsNavItem[];
		active: string;
		label?: string;
	}

	let { items, active, label = "Settings" }: Props = $props();

	const options = $derived(items.map((item) => ({ value: item.id, label: item.label })));
	const ActiveGlyph = $derived(items.find((i) => i.id === active)?.icon);

	const jump = (id: string) => {
		const item = items.find((i) => i.id === id);
		if (item) void goto(routePath(item.href));
	};
</script>

<!-- below md the panel is only as wide as the phone, so the sidebar collapses into a
     native picker. seven rows would push the page content off the screen. the hairline
     below the picker takes the place of the sidebar edge. -->
<div class="flex w-full flex-col gap-4 md:hidden">
	<!-- the active tab is in the url, so a navigation updates it. there is no two-way binding -->
	<Select {options} value={active} onSelect={jump} {label} icon={ActiveGlyph} />
	<hr class="w-full border-0 border-t border-border-default" />
</div>

<Tabs
	tabs={items}
	{active}
	{label}
	vertical
	class="hidden shrink-0 md:flex md:w-44 md:self-stretch md:border-r md:border-border-default"
/>
