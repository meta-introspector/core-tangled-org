<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import CircleDot from "$icon/circle-dot";
	import CircleX from "$icon/circle-x";
	import CircleCheck from "$icon/circle-check";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";

	export const statePill = tv({
		base: "inline-flex items-center gap-1 rounded-sm px-2 py-1 typography-paragraph-small text-foreground-on-emphasis select-none",
		variants: {
			state: {
				open: "bg-background-success-emphasis",
				closed: "bg-background-emphasis dark:bg-background-subtle",
				merged: "bg-background-info-emphasis"
			}
		},
		defaultVariants: {
			state: "open"
		}
	});

	export type StatePillVariants = VariantProps<typeof statePill>;
	export type TicketState = NonNullable<StatePillVariants["state"]>;

	const ICONS = {
		issue: {
			open: CircleDot,
			closed: CircleX,
			merged: CircleCheck
		},
		pull: {
			open: GitPullRequest,
			closed: GitPullRequestClosed,
			merged: GitMerge
		}
	} as const;

	const LABELS: Record<TicketState, string> = {
		open: "Open",
		closed: "Closed",
		merged: "Merged"
	};
</script>

<script lang="ts">
	interface Props {
		isPull?: boolean;
		state?: TicketState;
		class?: string;
	}

	let { isPull = false, state = "open", class: className }: Props = $props();

	const kind = $derived(isPull ? "pull" : "issue");
	const Icon = $derived(ICONS[kind][state]);
	const label = $derived(LABELS[state]);
</script>

<span class={statePill({ state, class: className })}>
	<Icon class="size-3 shrink-0" aria-hidden="true" />
	<span>{label}</span>
</span>
