<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const tabPanel = tv({
		slots: {
			// the card itself: chrome only, so its box can hold still and stay welded to
			// the tab bar above it while a transition moves what's inside
			surface:
				"rounded-sm border border-border-default bg-background-default text-foreground-default",
			// everything the caller lays out lives in here, which is also what a tab
			// transition travels — see the [data-tab-motion] rules in app.css
			body: ""
		},
		variants: {
			// the common surface padding; turn off to lay out children yourself
			padded: {
				true: { body: "px-6 py-4" },
				false: {}
			}
		},
		defaultVariants: {
			padded: true
		}
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		// tag to render as; a semantic <section> by default
		as?: string;
		padded?: boolean;
		class?: string;
		children: Snippet;
	}

	let { as = "section", padded = true, class: className, children }: Props = $props();

	const style = $derived(tabPanel({ padded }));
</script>

<svelte:element this={as} class={style.surface()} data-tab-panel>
	<div class={style.body({ class: className })}>
		{@render children()}
	</div>
</svelte:element>
