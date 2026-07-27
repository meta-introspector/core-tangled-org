<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const issueStatePill = tv({
		base: "inline-flex items-center gap-1.5 rounded px-2 py-[5px] text-sm text-foreground-on-emphasis select-none",
		variants: {
			state: {
				open: "bg-background-success-emphasis",
				closed: "bg-foreground-muted"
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
	import CircleX from "$icon/circle-x";

	interface Props {
		state: IssueStatePillVariants["state"];
		class?: string;
	}

	let { state = "open", class: className }: Props = $props();

	const Icon = $derived(state === "closed" ? CircleX : CircleDot);
	const label = $derived(state === "closed" ? "Closed" : "Open");
</script>

<span class={issueStatePill({ state, class: className })}>
	<Icon class="size-3 shrink-0" aria-hidden="true" />
	{label}
</span>
