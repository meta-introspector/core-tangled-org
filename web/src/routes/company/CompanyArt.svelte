<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	/*
	 * Three strands drifting across the page and loosely twisting around each other: two in
	 * the hairline grey, one in the thread colour that ties a single loop on the way. Static,
	 * faded out at both ends. Drawn in a 1000 × 160 frame stretched to the column's width.
	 */
	const STRANDS = [
		{ d: "M0 92 C 160 40, 300 130, 470 82 S 760 40, 1000 96", accent: false },
		{ d: "M0 70 C 180 120, 320 50, 500 96 S 800 128, 1000 64", accent: false },
		{
			d: "M0 84 C 150 110, 290 60, 430 86 C 520 102, 540 40, 500 44 C 462 48, 480 104, 560 96 C 700 82, 840 52, 1000 82",
			accent: true
		}
	];
</script>

<div class="ca" aria-hidden="true">
	<svg viewBox="0 0 1000 160" preserveAspectRatio="none">
		<defs>
			<linearGradient id="ca-fade" x1="0" x2="1">
				<stop offset="0" stop-color="#fff" stop-opacity="0" />
				<stop offset="0.25" stop-color="#fff" />
				<stop offset="0.75" stop-color="#fff" />
				<stop offset="1" stop-color="#fff" stop-opacity="0" />
			</linearGradient>
			<!-- in user space, wider than the paths: a bounding-box mask ignores stroke width and
			     shaves the top off the loop -->
			<mask id="ca-mask" maskUnits="userSpaceOnUse" x="0" y="-40" width="1000" height="240">
				<rect y="-40" width="1000" height="240" fill="url(#ca-fade)" />
			</mask>
		</defs>
		<g mask="url(#ca-mask)">
			{#each STRANDS as strand (strand.d)}
				<path class={["ca-strand", strand.accent && "ca-accent"]} d={strand.d} />
			{/each}
		</g>
	</svg>
</div>

<style>
	.ca {
		width: 100%;
		height: clamp(96px, 14vw, 160px);
	}
	svg {
		display: block;
		width: 100%;
		height: 100%;
		overflow: visible;
	}
	.ca-strand {
		fill: none;
		stroke: var(--line);
		stroke-width: 1.25;
		stroke-linecap: round;
		vector-effect: non-scaling-stroke;
		opacity: 0.8;
	}
	.ca-accent {
		stroke: var(--thread);
		opacity: 0.7;
	}
</style>
