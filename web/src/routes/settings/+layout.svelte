<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { page } from "$app/state";
	import type { SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import Person from "$icon/person";
	import Key from "$icon/key";
	import Envelope from "$icon/envelope";
	import Bell from "$icon/bell";
	import Knot from "$icon/knot";
	import Spindle from "$icon/spindle";
	import Globe from "$icon/globe";
	import Building from "$icon/building";

	let { children } = $props();

	const items: SettingsNavItem[] = [
		{ id: "profile", label: "Profile", href: "/settings", icon: Person },
		{
			id: "organizations",
			label: "Organizations",
			href: "/settings/organizations",
			icon: Building
		},
		{ id: "keys", label: "Keys", href: "/settings/keys", icon: Key },
		{ id: "emails", label: "Emails", href: "/settings/emails", icon: Envelope },
		{
			id: "notifications",
			label: "Notifications",
			href: "/settings/notifications",
			icon: Bell
		},
		{ id: "knots", label: "Knots", href: "/settings/knots", icon: Knot },
		{ id: "spindles", label: "Spindles", href: "/settings/spindles", icon: Spindle },
		{ id: "sites", label: "Sites", href: "/settings/sites", icon: Globe }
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
