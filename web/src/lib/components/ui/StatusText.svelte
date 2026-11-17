<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";
	import Check from "$icon/check";
	import Spinner from "#lib/components/ui/Spinner.svelte";

	interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
		state: "pending" | "done";
		children: Snippet;
	}

	let { state, children, ...rest }: Props = $props();
</script>

<span
	role="status"
	class={[
		"flex items-center typography-paragraph-small",
		state === "done" ? "gap-2xs text-foreground-success" : "gap-xs text-foreground-muted"
	]}
	{...rest}
>
	{#if state === "done"}
		<Check class="size-4" aria-hidden="true" />
	{:else}
		<Spinner class="size-4" />
	{/if}
	{@render children()}
</span>
