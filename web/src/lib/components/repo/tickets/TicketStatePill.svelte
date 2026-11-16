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
			base: "inline-flex items-center gap-2xs rounded-md py-3xs select-none",
			icon: "shrink-0"
		},
		variants: {
			state: {
				open: "",
				closed: "",
				completed: ""
			},
			tone: {
				emphasis: "text-foreground-on-emphasis",
				subtle: ""
			},
			size: {
				small: {
					base: "px-1.5 typography-paragraph-small",
					icon: "size-3.5"
				},
				regular: { base: "px-xs typography-paragraph-regular", icon: "size-3.5" }
			},
			iconOnly: {
				true: { base: "justify-center px-3xs" }
			}
		},
		compoundVariants: [
			{ tone: "emphasis", state: "open", class: "bg-background-success-emphasis" },
			{
				tone: "emphasis",
				state: "closed",
				class: "bg-background-emphasis dark:bg-background-subtle"
			},
			{ tone: "emphasis", state: "completed", class: "bg-background-info-emphasis" }
		],
		defaultVariants: {
			state: "open",
			tone: "emphasis",
			size: "regular",
			iconOnly: false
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

	export const TICKET_STATE_TEXT = {
		issue: {
			open: "text-foreground-success",
			closed: "text-foreground-muted",
			completed: "text-foreground-info"
		},
		pull: {
			open: "text-foreground-success",
			closed: "text-foreground-danger",
			completed: "text-foreground-info"
		}
	} as const;

	const SUBTLE_BACKGROUNDS = {
		issue: {
			open: "bg-background-success-subtle",
			closed: "bg-background-inset",
			completed: "bg-background-info-subtle"
		},
		pull: {
			open: "bg-background-success-subtle",
			closed: "bg-background-danger-subtle",
			completed: "bg-background-info-subtle"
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
		tone?: StatePillVariants["tone"];
		iconOnly?: boolean;
	}

	let {
		isPull = false,
		state = "open",
		class: className,
		size,
		tone = "emphasis",
		iconOnly = false
	}: Props = $props();

	const kind = $derived(isPull ? "pull" : "issue");
	const Icon = $derived(TICKET_STATE_ICONS[kind][state]);
	// a completed pull is a merged one
	const label = $derived(isPull && state === "completed" ? "Merged" : LABELS[state]);
	const style = $derived(statePill({ state, size, tone, iconOnly }));
	const toneClass = $derived(
		tone === "subtle"
			? `${SUBTLE_BACKGROUNDS[kind][state]} ${TICKET_STATE_TEXT[kind][state]}`
			: ""
	);
</script>

<span
	data-testid="ticketStatePill"
	data-state={state}
	class={style.base({ class: [toneClass, className] })}
	title={iconOnly ? label : undefined}
>
	<Icon class={style.icon()} aria-hidden="true" />
	<span class={iconOnly ? "sr-only" : undefined}>{label}</span>
</span>
