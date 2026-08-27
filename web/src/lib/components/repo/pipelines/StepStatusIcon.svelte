<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const stepStatusIcon = tv({
		slots: {
			root: "grid size-4 shrink-0 place-items-center",
			chip: "grid size-4 place-items-center rounded-[5px]",
			dot: "size-1.25 rounded-xs bg-background-strong",
			spinner: "size-3 text-foreground-muted"
		},
		variants: {
			status: {
				pending: {},
				active: {},
				done: { chip: "bg-background-success-subtle text-foreground-success" },
				error: {
					chip: "bg-background-danger-subtle text-foreground-danger dark:text-foreground-danger-subtle"
				}
			}
		}
	});

	export type StepStatusIconVariants = VariantProps<typeof stepStatusIcon>;
</script>

<script lang="ts">
	import { onMount, untrack } from "svelte";
	import Check from "$icon/check";
	import X from "$icon/x";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import { POP_DURATION, POP_EASING } from "$lib/motion/spring";
	import type { StepStatus } from "./logs";

	interface Props {
		status: StepStatus;
		/** false when the step's state was settled before it appeared, so nothing pops */
		animate?: boolean;
		class?: string;
	}

	let { status, animate = true, class: className }: Props = $props();

	let mounted = $state(false);

	onMount(() => {
		mounted = true;
	});

	// nothing pops on the first paint. reading the flags untracked is what keeps it
	// that way: this only recomputes when the status changes, so flipping one of them
	// a frame later cannot hand the animation to a chip already sitting on screen
	const popping = $derived.by(() => {
		void status;
		return untrack(() => mounted && animate);
	});

	const slots = $derived(stepStatusIcon({ status }));
</script>

<span class={slots.root({ class: className })}>
	{#if status === "done"}
		<span
			class={slots.chip()}
			class:pop={popping}
			style:--pop-duration="{POP_DURATION}ms"
			style:--pop-easing={POP_EASING}
		>
			<Check class="size-2.75" aria-hidden="true" />
		</span>
	{:else if status === "error"}
		<span
			class={slots.chip()}
			class:pop={popping}
			style:--pop-duration="{POP_DURATION}ms"
			style:--pop-easing={POP_EASING}
		>
			<X class="size-2.5" aria-hidden="true" />
		</span>
	{:else if status === "active"}
		<Spinner class={slots.spinner()} />
	{:else}
		<span class={slots.dot()}></span>
	{/if}
</span>

<style>
	@keyframes pop {
		from {
			opacity: 0;
			transform: scale(0.4);
		}
		to {
			opacity: 1;
			transform: scale(1);
		}
	}

	@keyframes pop-fade {
		from {
			opacity: 0;
		}
		to {
			opacity: 1;
		}
	}

	.pop {
		animation: pop var(--pop-duration) var(--pop-easing);
	}

	@media (prefers-reduced-motion: reduce) {
		.pop {
			animation: pop-fade var(--pop-duration) linear;
		}
	}
</style>
