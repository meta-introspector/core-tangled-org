<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const issueStatePill = tv({
		base: "inline-flex items-center gap-1 rounded-sm px-2 py-1 typography-paragraph-small text-foreground-on-emphasis select-none",
		variants: {
			state: {
				open: "bg-background-success-emphasis",
				closed: "bg-background-emphasis dark:bg-background-subtle"
			}
		},
		defaultVariants: {
			state: "open"
		}
	});

	export type IssueStatePillVariants = VariantProps<typeof issueStatePill>;
</script>

<script lang="ts">
	import CircleDot from "$icon/circle-dot";
	import Ban from "$icon/ban";

	interface Props {
		state: IssueStatePillVariants["state"];
		class?: string;
	}

	let { state = "open", class: className }: Props = $props();

	const Icon = $derived(state === "closed" ? Ban : CircleDot);
	const label = $derived(state === "closed" ? "Closed" : "Open");
</script>

<span class={issueStatePill({ state, class: className })}>
	<Icon class="size-3 shrink-0" aria-hidden="true" />
	<!--
		the ascent and the descent of Inter are not symmetric in the line box, so a label at
		the mathematical center looks too high. this rule moves only the text, with a
		transform, so the icon and the height of the pill stay the same. the result puts the
		label at its optical center.
	-->
	<span>{label}</span>
</span>
