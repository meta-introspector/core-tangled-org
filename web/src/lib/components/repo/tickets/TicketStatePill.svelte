<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";
	import CircleDot from "$icon/circle-dot";
	import CircleX from "$icon/circle-x";
	import CircleCheck from "$icon/circle-check";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";

	export const statePill = tv({
		slots: {
			base: "tngl-badge inline-flex items-center gap-2xs rounded-md py-3xs select-none",
			icon: "shrink-0"
		},
		variants: {
			state: {
				open: "bg-background-success-emphasis text-foreground-on-success-emphasis",
				closed: "bg-background-emphasis text-foreground-inverted dark:bg-background-subtle dark:text-foreground-default",
				completed: "bg-background-info-emphasis text-foreground-on-info-emphasis"
			},
			size: {
				small: {
					base: "px-1.5 typography-paragraph-small",
					icon: "size-3.5"
				},
				regular: { base: "px-xs typography-paragraph-regular", icon: "size-3.5" }
			}
		},
		defaultVariants: {
			state: "open",
			size: "regular"
		}
	});

	export type StatePillVariants = VariantProps<typeof statePill>;
	export type TicketState = NonNullable<StatePillVariants["state"]>;

	export const TICKET_STATE_ICONS = {
		issue: {
			open: CircleDot,
			closed: CircleX,
			completed: CircleCheck
		},
		pull: {
			open: GitPullRequest,
			closed: GitPullRequestClosed,
			completed: GitMerge
		}
	} as const;

	const LABELS: Record<TicketState, string> = {
		open: "Open",
		closed: "Closed",
		completed: "Completed"
	};
</script>

<script lang="ts">
	interface Props {
		isPull?: boolean;
		state?: TicketState;
		class?: string;
		size?: StatePillVariants["size"];
	}

	let { isPull = false, state = "open", class: className, size }: Props = $props();

	const kind = $derived(isPull ? "pull" : "issue");
	const Icon = $derived(TICKET_STATE_ICONS[kind][state]);
	// a completed pull is a merged one
	const label = $derived(isPull && state === "completed" ? "Merged" : LABELS[state]);
	const style = $derived(statePill({ state, size }));
</script>

<span data-testid="ticketStatePill" data-state={state} class={style.base({ class: className })}>
	<Icon class={style.icon()} aria-hidden="true" />
	<span>{label}</span>
</span>
