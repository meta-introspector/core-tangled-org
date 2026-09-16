<script lang="ts">
	import Meta from "$lib/components/seo/Meta.svelte";
	import { page } from "$app/state";
	import type { SettingsNavItem } from "$lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "$lib/components/settings/SettingsPanel.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import { viewerIsOrganizationOwner } from "$lib/components/profile/organization/mock";
	import User from "$icon/user-round";
	import Volleyball from "$icon/volleyball";
	import Spool from "$icon/spool";
	import Globe from "$icon/globe";
	import Users from "$icon/users";
	import Lock from "$icon/lock";

	let { children } = $props();

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const base = $derived(`/${handle}/settings`);

	const items: SettingsNavItem[] = $derived([
		{ id: "profile", label: "Profile", href: base, icon: User },
		{ id: "knots", label: "Knots", href: `${base}/knots`, icon: Volleyball },
		{ id: "spindles", label: "Spindles", href: `${base}/spindles`, icon: Spool },
		{ id: "sites", label: "Sites", href: `${base}/sites`, icon: Globe },
		{ id: "members", label: "Members", href: `${base}/members`, icon: Users }
	]);

	const segment = $derived(page.url.pathname.split("/")[3] ?? "");
	const active = $derived(items.some((i) => i.id === segment) ? segment : "profile");
</script>

<Meta noindex title="Organization settings" />

<div class="flex w-full flex-col items-center md:px-4 md:pt-16 md:pb-32">
	<div class="flex w-full max-w-300 flex-col">
		{#if viewerIsOrganizationOwner}
			<SettingsPanel {items} {active} label="Organization">
				{@render children()}
			</SettingsPanel>
		{:else}
			<EmptyState icon={Lock} message="You do not have access to these settings." />
		{/if}
	</div>
</div>
