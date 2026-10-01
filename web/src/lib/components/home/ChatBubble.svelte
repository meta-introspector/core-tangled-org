<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const chatBubble = tv({
		base: "max-w-[80%] rounded-3xl px-md py-sm typography-paragraph-large",
		variants: {
			side: {
				sent: "bg-background-info-emphasis text-foreground-on-emphasis",
				received: "bg-background-muted text-foreground-default"
			},
			tail: { true: "", false: "" }
		},
		compoundVariants: [
			{ side: "sent", tail: true, class: "rounded-br-lg" },
			{ side: "received", tail: true, class: "rounded-bl-lg" }
		],
		defaultVariants: { side: "received", tail: true }
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ChatSide } from "$lib/components/home/chat";

	interface Props {
		side: ChatSide;
		tail?: boolean;
		avatar?: Snippet;
		children: Snippet;
		class?: string;
	}

	let { side, tail = true, avatar, children, class: className = "" }: Props = $props();
</script>

<div class={["flex w-full items-end gap-xs", side === "sent" && "justify-end", className]}>
	{#if avatar}
		<span class="w-8 shrink-0">
			{#if tail}
				{@render avatar()}
			{/if}
		</span>
	{/if}
	<p class={chatBubble({ side, tail })}>
		{@render children()}
	</p>
</div>
