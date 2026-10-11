<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ChatAvatar from "$lib/components/home/ChatAvatar.svelte";
	import ShieldDirectDenounce from "$lib/components/icons/ShieldDirectDenounce.svelte";
	import ShieldDirectVouch from "$lib/components/icons/ShieldDirectVouch.svelte";

	const { Story } = defineMeta({
		title: "Home/ChatAvatar",
		component: ChatAvatar,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" args={{ handle: "alice.tngl.sh" }} />

<Story name="Vouched" args={{ handle: "alice.tngl.sh", badge: ShieldDirectVouch }} />

<Story name="Denounced" args={{ handle: "alice.tngl.sh", badge: ShieldDirectDenounce }} />
