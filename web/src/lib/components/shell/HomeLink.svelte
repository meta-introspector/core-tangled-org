<script lang="ts">
	import { resolve } from "$app/paths";
	import type { Snippet } from "svelte";
	import { cn } from "tailwind-variants";

	let { class: className, children }: { class?: string; children: Snippet } = $props();
</script>

<!-- the logo that takes you home, the way an app icon does: no underline, a focus ring -->
<a
	href={resolve("/")}
	aria-label="Tangled home"
	class={cn(
		"flex shrink-0 items-center gap-xs rounded-md no-underline select-none hover:no-underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus",
		className
	)}
>
	{@render children()}
</a>
