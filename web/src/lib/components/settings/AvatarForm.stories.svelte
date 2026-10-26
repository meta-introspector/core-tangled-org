<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import AvatarForm from "#lib/components/settings/AvatarForm.svelte";

	const { Story } = defineMeta({
		title: "Settings/AvatarForm",
		component: AvatarForm,
		tags: ["autodocs"],
		args: {
			backHref: "/settings",
			did: "did:plc:alice",
			handle: "alice.tngl.sh",
			hasAvatar: true,
			onsave: fn(async () => {})
		}
	});
</script>

<Story name="With avatar" />

<Story name="Without avatar" args={{ hasAvatar: false }} />
