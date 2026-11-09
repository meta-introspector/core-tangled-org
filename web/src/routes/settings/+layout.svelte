<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { page } from "$app/state";
	import type { SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import User from "$icon/user-round";
	import Key from "$icon/key";
	import Mail from "$icon/mail";
	import Bell from "$icon/bell";
	import Volleyball from "$icon/volleyball";
	import Spool from "$icon/spool";
	import Globe from "$icon/globe";
	import Building2 from "$icon/building-2";
	import SlidersHorizontal from "$icon/sliders-horizontal";

	let { children } = $props();

	const items: SettingsNavItem[] = [
		{ id: "profile", label: "Profile", href: "/settings", icon: User },
		{
			id: "organizations",
			label: "Organizations",
			href: "/settings/organizations",
			icon: Building2
		},
		{ id: "keys", label: "Keys", href: "/settings/keys", icon: Key },
		{ id: "emails", label: "Emails", href: "/settings/emails", icon: Mail },
		{
			id: "notifications",
			label: "Notifications",
			href: "/settings/notifications",
			icon: Bell
		},
		{ id: "knots", label: "Knots", href: "/settings/knots", icon: Volleyball },
		{ id: "spindles", label: "Spindles", href: "/settings/spindles", icon: Spool },
		{ id: "sites", label: "Sites", href: "/settings/sites", icon: Globe },
		{ id: "advanced", label: "Advanced", href: "/settings/advanced", icon: SlidersHorizontal }
	];

	const segment = $derived(page.url.pathname.replace(/^\/settings\/?/, "").split("/")[0]);
	const active = $derived(segment && items.some((i) => i.id === segment) ? segment : "profile");
</script>

<Meta noindex title="Settings" />

<div class="flex w-full flex-col items-center md:px-md md:pt-5xl md:pb-32">
	<div class="flex w-full max-w-300 flex-col">
		<SettingsPanel {items} {active}>
			{@render children()}
		</SettingsPanel>
	</div>
</div>
