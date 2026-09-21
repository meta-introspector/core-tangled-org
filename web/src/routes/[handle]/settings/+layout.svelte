<script lang="ts">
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

{#if viewerIsOrganizationOwner}
	<SettingsPanel
		{items}
		{active}
		label="Organization"
		class="border-0 md:rounded-none md:border-0"
	>
		{@render children()}
	</SettingsPanel>
{:else}
	<EmptyState icon={Lock} message="You do not have access to these settings." />
{/if}
