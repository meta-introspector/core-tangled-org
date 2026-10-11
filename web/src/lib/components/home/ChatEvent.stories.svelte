<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import ChatEvent from "$lib/components/home/ChatEvent.svelte";
	import ShieldDirectDenounce from "$lib/components/icons/ShieldDirectDenounce.svelte";

	const { Story } = defineMeta({
		title: "Home/ChatEvent",
		component: ChatEvent,
		tags: ["autodocs"]
	});
</script>

<Story
	name="Closed"
	args={{
		icon: GitPullRequestClosed,
		actor: "You",
		action: "closed",
		target: "this pull request"
	}}
/>

<Story
	name="Denounced"
	args={{
		icon: ShieldDirectDenounce,
		actor: "You",
		action: "denounced",
		target: "alice.tngl.sh",
		tone: "danger"
	}}
/>
