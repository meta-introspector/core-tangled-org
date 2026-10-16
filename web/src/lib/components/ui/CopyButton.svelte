<script module lang="ts">
	export type CopyStatus = "idle" | "copied" | "error";
</script>

<script lang="ts">
	import Copy from "$icon/copy";
	import X from "$icon/x";
	import {
		CROSSFADE_DURATION,
		CROSSFADE_EASING,
		DRAW_DURATION,
		DRAW_EASING
	} from "#lib/motion/spring.ts";
	import { prefersReducedMotion } from "svelte/motion";
	import Button, { buttonIcon, type ButtonVariants } from "#lib/components/ui/Button.svelte";

	interface Props {
		value: string;
		label?: string;
		copiedLabel?: string;
		errorLabel?: string;
		showLabel?: boolean;
		timeout?: number;
		variant?: ButtonVariants["variant"];
		size?: ButtonVariants["size"];
		disabled?: boolean;
		onCopy?: (value: string) => void;
		onError?: (reason: unknown) => void;
		title?: string;
		"aria-label"?: string;
		class?: string;
	}

	let {
		value,
		label = "Copy",
		copiedLabel = "Copied",
		errorLabel = "Failed",
		showLabel = false,
		timeout = 2000,
		variant = "ghost",
		size = "small",
		disabled = false,
		onCopy,
		onError,
		class: className,
		title,
		"aria-label": ariaLabel
	}: Props = $props();

	let status = $state<CopyStatus>("idle");
	let timer: ReturnType<typeof setTimeout> | undefined;

	$effect(() => () => clearTimeout(timer));

	const copy = async () => {
		try {
			await navigator.clipboard.writeText(value);
			status = "copied";
			onCopy?.(value);
		} catch (reason) {
			status = "error";
			onError?.(reason);
		}
		clearTimeout(timer);
		timer = setTimeout(() => (status = "idle"), timeout);
	};

	const iconSize = $derived(buttonIcon({ size }));
	const draw = $derived(prefersReducedMotion.current ? 0 : DRAW_DURATION);
	const layer = (key: CopyStatus) =>
		`swap-layer ${iconSize}${key === status ? "" : " swap-icon-out"}`;
	const labels = $derived<[CopyStatus, string][]>([
		["idle", label],
		["copied", copiedLabel],
		["error", errorLabel]
	]);
</script>

<Button
	{variant}
	{size}
	{disabled}
	class={className}
	{title}
	aria-label={ariaLabel ?? label}
	onclick={() => void copy()}
	style="--swap-duration: {CROSSFADE_DURATION}ms; --swap-easing: {CROSSFADE_EASING}; --copy-draw: {draw}ms; --copy-draw-ease: {DRAW_EASING}"
>
	<span class="cell {iconSize} grid shrink-0" data-status={status} aria-hidden="true">
		<Copy class={layer("idle")} />
		<!-- lucide's check reversed, so the stroke draws from the short leg up to the
		     tip the way a hand would write it. pathLength normalises the dash to 1. -->
		<svg
			class={layer("copied")}
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			stroke-width="2"
			stroke-linecap="round"
			stroke-linejoin="round"
		>
			<path class="check" pathLength="1" d="M4 12l5 5L20 6" />
		</svg>
		<X class={layer("error")} />
	</span>
	{#if showLabel}
		<span class="grid" aria-hidden="true">
			{#each labels as [key, text] (key)}
				<span class={["whitespace-nowrap swap-layer", key !== status && "swap-label-out"]}
					>{text}</span
				>
			{/each}
		</span>
	{/if}
	<span role="status" aria-live="polite" class="sr-only">
		{status === "copied" ? copiedLabel : status === "error" ? errorLabel : ""}
	</span>
</Button>

<style>
	.check {
		stroke-dasharray: 1;
		stroke-dashoffset: 1;
		transition: stroke-dashoffset var(--copy-draw) var(--copy-draw-ease);
	}

	.cell[data-status="copied"] .check {
		stroke-dashoffset: 0;
	}
</style>
