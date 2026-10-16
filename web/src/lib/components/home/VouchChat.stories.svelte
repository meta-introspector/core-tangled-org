<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import VouchChat from "#lib/components/home/VouchChat.svelte";
	import type { ChatScript } from "#lib/components/home/chat.ts";
	import { vouchChats } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/VouchChat",
		component: VouchChat,
		tags: ["autodocs"]
	});
</script>

{#snippet frame(scripts: ChatScript[])}
	<div class="flex h-136 items-center justify-center rounded-3xl bg-background-subtle p-md">
		<VouchChat {scripts} />
	</div>
{/snippet}

<Story name="Random" asChild>
	{@render frame(Object.values(vouchChats))}
</Story>

<Story name="Vouch" asChild>
	{@render frame([vouchChats.vouch])}
</Story>

<Story name="Denounce" asChild>
	{@render frame([vouchChats.denounce])}
</Story>
