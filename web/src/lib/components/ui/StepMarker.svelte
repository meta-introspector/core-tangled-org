<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const stepMarker = tv({
		base: "flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted"
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		class?: string;
		children: Snippet;
	}

	let { class: className, children }: Props = $props();
</script>

<div class={stepMarker({ class: className })}>
	{@render children()}
</div>
