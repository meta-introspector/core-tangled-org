<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const settingsList = tv({
		base: "flex w-full flex-col divide-y divide-border-default rounded-sm border border-border-default *:py-sm *:first:pt-none *:last:pb-none",
		variants: {
			padding: {
				regular: "p-sm",
				small: "p-xs"
			}
		},
		defaultVariants: {
			padding: "regular"
		}
	});

	export type SettingsListVariants = VariantProps<typeof settingsList>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		padding?: SettingsListVariants["padding"];
		class?: string;
		children: Snippet;
	}

	let { padding = "regular", class: className, children }: Props = $props();

	const classes = $derived(settingsList({ padding, class: className }));
</script>

<div class={classes}>
	{@render children()}
</div>
