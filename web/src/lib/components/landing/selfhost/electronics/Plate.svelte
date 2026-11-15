<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Insert } from "#lib/components/landing/selfhost/electronics/insert.svelte.ts";
	import { setGlint } from "#lib/components/landing/selfhost/electronics/Solid.svelte";

	interface Props {
		insert: Insert;
		labels: { insert: string; eject: string };
		svg?: SVGSVGElement;
		size?: number;
		class?: string;
		/** Called on each click that moves the part, with where it is headed. */
		ontoggle?: (inserted: boolean) => void;
		children: Snippet;
	}

	let {
		insert,
		labels,
		svg = $bindable(),
		size = 680,
		class: className = "",
		ontoggle,
		children
	}: Props = $props();

	const uid = $props.id();
	setGlint(uid);

	const toggle = () => {
		if (insert.moving) return;
		insert.toggle();
		ontoggle?.(insert.inserted);
	};
</script>

<button
	type="button"
	class="block size-full cursor-pointer rounded-3xl focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-border-focus {className}"
	aria-pressed={insert.inserted}
	aria-busy={insert.moving}
	aria-label={insert.inserted ? labels.eject : labels.insert}
	onclick={toggle}
>
	<svg
		bind:this={svg}
		viewBox="0 0 {size} {size}"
		class="sh-art size-full overflow-visible"
		stroke-linejoin="round"
		stroke-linecap="round"
		aria-hidden="true"
	>
		<defs>
			<linearGradient id="{uid}-glint" x2="1" y2="1">
				<stop offset="0" class="sh-glint-stop" />
				<stop offset="0.09" class="sh-glint-stop" stop-opacity="0.45" />
				<stop offset="0.24" class="sh-glint-stop" stop-opacity="0" />
				<stop offset="0.78" class="sh-glint-stop" stop-opacity="0" />
				<stop offset="0.91" class="sh-glint-stop" stop-opacity="0.35" />
				<stop offset="1" class="sh-glint-stop" stop-opacity="0.8" />
			</linearGradient>
			<linearGradient id="{uid}-sheen" x2="1" y2="1">
				<stop offset="0" class="sh-sheen-stop" />
				<stop offset="0.5" class="sh-sheen-stop" stop-opacity="0" />
			</linearGradient>
			<filter id="{uid}-glow" x="-10%" y="-10%" width="120%" height="120%">
				<feGaussianBlur stdDeviation="1.5" />
			</filter>
		</defs>
		{@render children()}
	</svg>
</button>
