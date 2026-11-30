<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import SettingsNav, { type SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import Person from "$icon/person";
	import Key from "$icon/key";
	import Envelope from "$icon/envelope";
	import Bell from "$icon/bell";
	import Knot from "$icon/knot";
	import Spindle from "$icon/spindle";
	import Globe from "$icon/globe";

	const items: SettingsNavItem[] = [
		{ id: "profile", label: "Profile", href: "/settings", icon: Person },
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

	const { Story } = defineMeta({
		title: "Settings/SettingsNav",
		component: SettingsNav,
		tags: ["autodocs"],
		render: template,
		args: { items, active: "profile" }
	});
</script>

{#snippet template(args: ComponentProps<typeof SettingsNav>)}
	<div class="flex h-142 w-44 items-stretch">
		<SettingsNav {...args} />
	</div>
{/snippet}

<Story name="Default" />

<Story name="Active elsewhere" args={{ active: "notifications" }} />

<Story name="Collapsed" args={{ active: "keys" }}>
	{#snippet template(args)}
		<div class="flex w-94.5 items-stretch">
			<SettingsNav {...args} />
		</div>
	{/snippet}
</Story>

<Story
	name="No icons"
	args={{ items: items.map(({ id, label, href }) => ({ id, label, href })) }}
/>
