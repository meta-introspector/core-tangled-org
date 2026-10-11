<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ChatAvatar from "$lib/components/home/ChatAvatar.svelte";
	import ChatBubble from "$lib/components/home/ChatBubble.svelte";

	const { Story } = defineMeta({
		title: "Home/ChatBubble",
		component: ChatBubble,
		tags: ["autodocs"]
	});
</script>

{#snippet avatar()}
	<ChatAvatar handle="alice.tngl.sh" />
{/snippet}

<Story name="Sent" asChild>
	<div class="flex w-medium flex-col gap-1.5">
		<ChatBubble side="sent" tail={false}>how does this PR fix the bug?</ChatBubble>
		<ChatBubble side="sent">it touches the whole parser</ChatBubble>
	</div>
</Story>

<Story name="Received" asChild>
	<div class="flex w-medium flex-col gap-1.5">
		<ChatBubble side="received" tail={false} {avatar}>idk</ChatBubble>
		<ChatBubble side="received" {avatar}>i just asked AI</ChatBubble>
	</div>
</Story>
