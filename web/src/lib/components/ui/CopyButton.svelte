<script module lang="ts">
	export type CopyStatus = "idle" | "copied" | "error";
</script>

<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import Copy from "$icon/copy";
	import X from "$icon/x";
	import {
		CROSSFADE_DURATION,
		CROSSFADE_EASING,
		DRAW_DURATION,
		DRAW_EASING
	} from "$lib/motion/spring";
	import { prefersReducedMotion } from "svelte/motion";
	import Button, { buttonIcon, type ButtonVariants } from "$lib/components/ui/Button.svelte";

	interface Props {
		value: string;
		href?: ResolvedPathname;
		icon?: Component<SvelteHTMLElements["svg"]>;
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
		href,
		icon: Icon = Copy,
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
	let labelWidths = $state<Partial<Record<CopyStatus, number>>>({});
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
	{href}
	{variant}
	{size}
	{disabled}
	class={className}
	{title}
	aria-label={ariaLabel ?? label}
	onclick={(event) => {
		event.preventDefault();
		void copy();
	}}
	style="--swap-duration: {CROSSFADE_DURATION}ms; --swap-easing: {CROSSFADE_EASING}; --copy-draw: {draw}ms; --copy-draw-ease: {DRAW_EASING}"
>
	<span class="cell {iconSize} grid shrink-0" data-status={status} aria-hidden="true">
		<Icon class={layer("idle")} />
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
		<span
			class="relative grid justify-items-center transition-[width] duration-(--swap-duration) ease-(--swap-easing)"
			style:width={labelWidths[status] === undefined ? undefined : `${labelWidths[status]}px`}
			aria-hidden="true"
		>
			{#each labels as [key, text] (key)}
				<span
					class={[
						"whitespace-nowrap swap-layer",
						key !== status && "absolute inset-x-0 mx-auto w-max swap-label-out"
					]}
					bind:offsetWidth={labelWidths[key]}>{text}</span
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
