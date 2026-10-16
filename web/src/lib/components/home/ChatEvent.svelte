<script lang="ts">
	import type { ChatEvent } from "#lib/components/home/chat.ts";

	interface Props extends Omit<ChatEvent, "kind" | "badge"> {
		class?: string;
	}

	let { icon, actor, action, target, tone = "default", class: className = "" }: Props = $props();

	const Icon = $derived(icon);
</script>

<p
	class={[
		"flex w-full items-center justify-center gap-xs typography-paragraph-regular text-foreground-subtle",
		className
	]}
>
	<Icon class="size-4" aria-hidden="true" />
	<span>
		<span class="font-semibold text-foreground-muted">{actor}</span>
		<span class={tone === "danger" ? "font-semibold text-foreground-danger" : undefined}
			>{action}</span
		>
		{target}
	</span>
</p>
