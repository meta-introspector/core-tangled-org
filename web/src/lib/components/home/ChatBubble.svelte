<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const chatBubble = tv({
		base: "max-w-[80%] rounded-3xl bg-linear-to-b px-md py-sm typography-paragraph-large",
		variants: {
			side: {
				sent: [
					"from-background-info-emphasis to-background-info-emphasis-hover text-foreground-on-emphasis dark:from-background-info-emphasis-hover dark:to-background-info-emphasis",
					"shadow-[inset_0_-2px_0_0_var(--color-alpha-dark-25),inset_0_1px_0_0_var(--color-alpha-light-20)] dark:shadow-[inset_0_-2px_0_0_var(--color-alpha-light-25),inset_0_1px_0_0_var(--color-alpha-dark-20)]"
				],
				received: [
					"from-background-inset to-background-muted text-foreground-default dark:from-background-strong dark:to-background-muted",
					"shadow-[inset_0_-2px_0_0_var(--color-alpha-dark-10)] dark:shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-strong)]"
				]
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
	import type { ChatSide } from "#lib/components/home/chat.ts";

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
