<script lang="ts">
	import { resolve } from "$app/paths";
	import { untrack } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { quintOut } from "svelte/easing";
	import type { TransitionConfig } from "svelte/transition";
	import ArrowRight from "$icon/arrow-right";
	import Check from "$icon/check";
	import RouteOff from "$icon/route-off";
	import Telescope from "$icon/telescope";
	import Undo2 from "$icon/undo-2";
	import X from "$icon/x";
	import NumberFlip from "#lib/components/ui/NumberFlip.svelte";

	interface Props {
		href: string;
		remaining: number;
		offTrack: boolean;
		onExit: () => void;
		onNext: () => void;
	}

	let { href, remaining, offTrack, onExit, onNext }: Props = $props();

	const returnHref = $derived(resolve(href as "/"));
	const last = $derived(remaining === 0);

	let digits = $state(1);
	$effect.pre(() => {
		const length = String(remaining).length;
		if (length > untrack(() => digits)) digits = length;
	});

	const frame = (_node: Element, { duration }: { duration: number }): TransitionConfig => ({
		duration,
		easing: quintOut,
		css: (t) => `opacity: ${t}`
	});

	const rise = (_node: Element, { duration }: { duration: number }): TransitionConfig => ({
		duration,
		easing: quintOut,
		css: (t, u) =>
			prefersReducedMotion.current
				? `opacity: ${t}`
				: `transform: translateY(calc(${u * 100}% + ${u * 0.25}rem))`
	});
</script>

<div
	class="pointer-events-none fixed inset-0 z-50 overflow-hidden"
	aria-hidden="true"
	in:frame={{ duration: 200 }}
	out:frame={{ duration: 150 }}
>
	<div
		class="absolute inset-1 rounded-xl shadow-[0_0_0_100vmax_var(--color-background-info-emphasis)]"
	></div>
</div>

<div
	role="region"
	aria-label="Focus mode"
	class="fixed bottom-1 left-1/2 z-50 -translate-x-1/2 select-none"
	in:rise={{ duration: 200 }}
	out:rise={{ duration: 150 }}
>
	<div
		class="grid grid-cols-[1fr_auto_1fr] items-center gap-12 rounded-t-lg bg-background-info-emphasis px-4 py-2 text-sm text-foreground-on-emphasis"
	>
		<button
			type="button"
			class="flex cursor-pointer items-center gap-1 justify-self-start text-foreground-on-emphasis hover:opacity-80"
			onclick={onExit}
		>
			<X class="size-4" aria-hidden="true" /> Exit
		</button>

		<span class="flex items-center gap-2 whitespace-nowrap">
			<span class="grid items-center">
				<span class="swap flex items-center gap-2" class:hidden-swap={offTrack}>
					<Telescope class="size-4" aria-hidden="true" /> Focusing
				</span>
				<span class="swap flex items-center gap-2" class:hidden-swap={!offTrack}>
					<RouteOff class="size-4 motion-safe:animate-pulse" aria-hidden="true" /> Off track
				</span>
			</span>
			<span class="swap flex items-center gap-1 opacity-75" class:hidden-swap={last}>
				<span class="inline-flex justify-end" style:min-width="{digits}ch">
					<NumberFlip value={remaining} />
				</span>
				remaining
			</span>
		</span>

		<span class="grid items-center justify-items-end">
			<a
				href={returnHref}
				class="swap flex items-center gap-1 text-foreground-on-emphasis no-underline hover:no-underline hover:opacity-80"
				class:hidden-swap={!offTrack}
				inert={!offTrack}
			>
				Return <Undo2 class="size-4" aria-hidden="true" />
			</a>
			<button
				type="button"
				class="swap grid cursor-pointer items-center text-foreground-on-emphasis hover:opacity-80"
				class:hidden-swap={offTrack}
				inert={offTrack}
				onclick={onNext}
			>
				<span class="swap flex items-center justify-end gap-1" class:hidden-swap={last}>
					Next <ArrowRight class="size-4" aria-hidden="true" />
				</span>
				<span class="swap flex items-center justify-end gap-1" class:hidden-swap={!last}>
					<Check class="size-4" aria-hidden="true" /> Finish
				</span>
			</button>
		</span>
	</div>
</div>

<style>
	.grid > .swap {
		grid-area: 1 / 1;
	}

	.swap {
		transition:
			opacity 150ms var(--ease-out-strong),
			filter 150ms var(--ease-out-strong),
			visibility 150ms;
	}

	.hidden-swap {
		visibility: hidden;
		opacity: 0;
		filter: blur(2px);
	}

	@media (prefers-reduced-motion: reduce) {
		.hidden-swap {
			filter: none;
		}
	}
</style>
