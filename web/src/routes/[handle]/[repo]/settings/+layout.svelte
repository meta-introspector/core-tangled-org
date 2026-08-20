<script lang="ts">
	import { page } from "$app/state";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import settingsSettingspanelSkeletonFixture from "$lib/bones/settings-settingspanel--skeleton-fixture.bones.json";
	import type { SettingsNavItem } from "$lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "$lib/components/settings/SettingsPanel.svelte";
	import SlidersHorizontal from "$icon/sliders-horizontal";
	import UsersRound from "$icon/users-round";
	import Layers from "$icon/layers";
	import Webhook from "$icon/webhook";
	import Globe from "$icon/globe";

	let { children, data } = $props();

	// drill-downs keep the parent tab active, so only the segment after settings matters
	const segment = $derived(page.route.id?.split("/")[4] ?? "");
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelSkeletonFixture} />
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	{@const base = `/${repo.ownerHandle}/${repo.name}/settings`}
	{@const items: SettingsNavItem[] = [
		{ id: "general", label: "General", href: base, icon: SlidersHorizontal },
		{ id: "access", label: "Access", href: `${base}/access`, icon: UsersRound },
		{ id: "pipelines", label: "Pipelines", href: `${base}/pipelines`, icon: Layers },
		{ id: "hooks", label: "Hooks", href: `${base}/hooks`, icon: Webhook },
		{ id: "sites", label: "Sites", href: `${base}/sites`, icon: Globe }
	]}
	{@const active = items.some((i) => i.id === segment) ? segment : "general"}
	<SettingsPanel {items} {active} label="Repository settings">
		{@render children()}
	</SettingsPanel>
</Pending>
