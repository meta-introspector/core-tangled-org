<script lang="ts">
	import type { Snippet } from "svelte";
	import SettingsNav, { type SettingsNavItem } from "$lib/components/settings/SettingsNav.svelte";

	interface Props {
		items: SettingsNavItem[];
		active: string;
		label?: string;
		children: Snippet;
	}

	let { items, active, label, children }: Props = $props();
</script>

<div
	class="flex w-full flex-col items-stretch gap-md border-y border-border-default bg-background-default px-sm pt-sm pb-xl md:min-h-150 md:flex-row md:items-start md:overflow-hidden md:rounded-sm md:border md:p-none"
>
	<SettingsNav {items} {active} {label} />

	<div class="flex min-w-0 flex-1 flex-col gap-xl md:gap-2xl md:px-md md:py-xl">
		{@render children()}
	</div>
</div>
