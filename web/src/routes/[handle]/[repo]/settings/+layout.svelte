<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import { page } from "$app/state";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import type { SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import SlidersHorizontal from "$icon/sliders-horizontal";
	import UsersRound from "$icon/users-round";
	import Layers from "$icon/layers";
	import Webhook from "$icon/webhook";
	import Globe from "$icon/globe";

	let { children, data } = $props();

	// drill-downs keep the parent tab active, so only the segment after settings matters
	const segment = $derived(page.route.id?.split("/")[4] ?? "");
	const owner = $derived(data.access.canAdminister);
	const base = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings`);
	const items = $derived<SettingsNavItem[]>([
		{ id: "general", label: "General", href: base, icon: SlidersHorizontal },
		...(owner && (!data.repo.private || hasPrivateRepos(data))
			? [{ id: "access", label: "Access", href: `${base}/access`, icon: UsersRound }]
			: []),
		{ id: "pipelines", label: "Pipelines", href: `${base}/pipelines`, icon: Layers },
		...(owner ? [{ id: "hooks", label: "Hooks", href: `${base}/hooks`, icon: Webhook }] : []),
		...(owner && data.repo.private === false
			? [{ id: "sites", label: "Sites", href: `${base}/sites`, icon: Globe }]
			: [])
	]);
	const active = $derived(items.some((item) => item.id === segment) ? segment : "general");
</script>

<SettingsPanel {items} {active} label="Repository settings">
	{#key page.url.pathname}
		<Pending>
			{#snippet skeleton()}
				<Bones capture={settingsSettingspanelContentSkeletonFixture} />
			{/snippet}
			{@render children()}
		</Pending>
	{/key}
</SettingsPanel>
