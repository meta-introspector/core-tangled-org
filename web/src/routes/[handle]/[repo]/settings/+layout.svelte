<script lang="ts">
	import { page } from "$app/state";
	import type { SettingsNavItem } from "$lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "$lib/components/settings/SettingsPanel.svelte";
	import TabContent from "$lib/components/ui/TabContent.svelte";
	import SlidersHorizontal from "$icon/sliders-horizontal";
	import UsersRound from "$icon/users-round";
	import Layers from "$icon/layers";
	import Webhook from "$icon/webhook";
	import Globe from "$icon/globe";

	let { children, data } = $props();

	const base = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings`);

	const items = $derived<SettingsNavItem[]>([
		{ id: "general", label: "General", href: base, icon: SlidersHorizontal },
		{ id: "access", label: "Access", href: `${base}/access`, icon: UsersRound },
		{ id: "pipelines", label: "Pipelines", href: `${base}/pipelines`, icon: Layers },
		{ id: "hooks", label: "Hooks", href: `${base}/hooks`, icon: Webhook },
		{ id: "sites", label: "Sites", href: `${base}/sites`, icon: Globe }
	]);

	// route ids look like /[handle]/[repo]/settings/<tab>/…, and a drill-down keeps
	// its parent tab active, so only the segment right after `settings` matters
	const segment = $derived(page.route.id?.split("/")[4] ?? "");
	const active = $derived(items.some((i) => i.id === segment) ? segment : "general");
</script>

<!-- the sub-nav is its own tab set, so it needs its own transition: the repo tabs
     above resolve every settings subpage to the one "settings" tab and sit this
     move out. travel is vertical here to follow the sidebar's plate, and the flex
     column has to live on the region itself or the sections inside lose their gap -->
<SettingsPanel {items} {active} label="Repository settings">
	<TabContent tabs={items} {active} vertical class="flex w-full min-w-0 flex-col gap-6 md:gap-8">
		{@render children()}
	</TabContent>
</SettingsPanel>
