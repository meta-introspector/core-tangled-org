<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import AvatarList, { type AvatarPerson } from "#lib/components/profile/AvatarList.svelte";

	const people: AvatarPerson[] = [
		{ did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "grace.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000001", handle: "alice.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000002", handle: "bob.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000003", handle: "charlie.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000004", handle: "dave.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000005", handle: "erin.tngl.sh" },
		{ did: "did:plc:aaaa000000000000000006", handle: "frank.tngl.sh" }
	];

	const { Story } = defineMeta({
		title: "Profile/AvatarList",
		component: AvatarList,
		tags: ["autodocs"],
		argTypes: {
			size: {
				control: "inline-radio",
				options: ["mini", "small", "regular", "large", "full"]
			}
		},
		args: {
			people,
			size: "regular"
		}
	});
</script>

<!-- more than five: the surplus collapses into a +N count -->
<Story name="Overflow" />

<!-- a handful, all shown -->
<Story name="A few" args={{ people: people.slice(0, 3) }} />

<!-- exactly at the cap, no overflow -->
<Story name="Exactly max" args={{ people: people.slice(0, 5) }} />

<!-- a single avatar -->
<Story name="Single" args={{ people: people.slice(0, 1) }} />

<!-- size variants -->
<Story name="Small" args={{ size: "small" }} />
<Story name="Large" args={{ size: "large" }} />
