<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import GitBranch from "$icon/git-branch";
	import GitHubMark from "#lib/components/icons/GitHubMark.svelte";
	import Logo from "#lib/components/ui/Logo.svelte";

	/*
	 * Repos travelling from GitHub to Dolly. The main thread ties a loop on the way across,
	 * as the landing's does; two fainter strands run above and below it. Drawn in a fixed
	 * 480 × 280 frame and scaled to the column, so the chips' offset paths and the svg
	 * share one coordinate space. The marks take the headings' emboss (EmbossFilter).
	 */
	const FRAME_W = 480;
	const THREAD =
		"M138 142 C 178 142, 186 84, 226 88 C 268 92, 262 158, 228 154 C 196 150, 222 104, 280 118 C 314 126, 318 140, 334 140";
	const STRANDS = ["M136 116 C 190 58, 280 46, 334 112", "M136 168 C 190 226, 280 238, 334 168"];
	const INTO_DOLLY = " L 406 140";
	const CHIPS = [
		{ path: STRANDS[0] + INTO_DOLLY, repo: "core", delay: 0 },
		{ path: THREAD + INTO_DOLLY, repo: "dotfiles", delay: 2.6 },
		{ path: STRANDS[1] + INTO_DOLLY, repo: "blog", delay: 5.2 }
	];
	const SPARKLES = [
		{ x: 448, y: 72, s: 0.8, delay: 0 },
		{ x: 336, y: 214, s: 0.55, delay: 1.8 },
		{ x: 462, y: 196, s: 0.45, delay: 3.4 }
	];

	let width = $state(FRAME_W);
</script>

<div class="mv" bind:clientWidth={width} aria-hidden="true">
	<div class="mv-frame" style:--s={Math.min(1, width / FRAME_W)}>
		<svg class="mv-lines" viewBox="0 0 480 280">
			<defs>
				<pattern id="mv-dots" width="14" height="14" patternUnits="userSpaceOnUse">
					<circle cx="1" cy="1" r="1" />
				</pattern>
				<radialGradient id="mv-fade">
					<stop offset="0.35" stop-color="#fff" />
					<stop offset="1" stop-color="#fff" stop-opacity="0" />
				</radialGradient>
				<mask id="mv-mask">
					<rect width="480" height="280" fill="url(#mv-fade)" />
				</mask>
				<marker
					id="mv-head"
					viewBox="0 0 10 10"
					refX="7"
					refY="5"
					markerWidth="9"
					markerHeight="9"
					orient="auto"
				>
					<path class="mv-head" d="M1.5 1.5 L7.5 5 L1.5 8.5" />
				</marker>
			</defs>

			<rect class="mv-grid" width="480" height="280" mask="url(#mv-mask)" />

			{#each STRANDS as d (d)}
				<path class="mv-strand" {d} marker-end="url(#mv-head)" />
			{/each}
			<path class="mv-thread" d={THREAD} pathLength="1" marker-end="url(#mv-head)" />

			{#each SPARKLES as sparkle (sparkle.x)}
				<path
					class="mv-sparkle"
					style:--delay="{sparkle.delay}s"
					transform="translate({sparkle.x} {sparkle.y}) scale({sparkle.s})"
					d="M0 -9 C 1 -2, 2 -1, 9 0 C 2 1, 1 2, 0 9 C -1 2, -2 1, -9 0 C -2 -1, -1 -2, 0 -9 Z"
				/>
			{/each}
		</svg>

		<span class="mv-halo mv-halo-from"></span>
		<span class="mv-halo mv-halo-to"></span>
		<GitHubMark class="mv-github" />
		<span class="mv-dolly-wrap"><Logo class="mv-dolly" /></span>

		{#each CHIPS as chip (chip.repo)}
			<span
				class="mv-chip"
				style:offset-path="path('{chip.path}')"
				style:--delay="{chip.delay}s"
			>
				<GitBranch />
				{chip.repo}
			</span>
		{/each}
	</div>
</div>

<style>
	.mv {
		position: relative;
		width: 100%;
		max-width: 480px;
		aspect-ratio: 480 / 280;
	}
	.mv-frame {
		position: absolute;
		inset: 0 auto auto 0;
		width: 480px;
		height: 280px;
		scale: var(--s);
		transform-origin: 0 0;
	}

	.mv-lines {
		position: absolute;
		inset: 0;
		overflow: visible;
	}
	.mv-grid {
		fill: url(#mv-dots);
	}
	#mv-dots circle {
		fill: var(--hairline);
	}

	.mv-thread {
		fill: none;
		stroke: var(--thread);
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-dasharray: 1;
		animation: mv-draw 2.6s var(--ease-in-out) 0.4s both;
	}
	.mv-strand {
		fill: none;
		stroke: var(--thread);
		stroke-width: 1.4;
		stroke-linecap: round;
		stroke-dasharray: 2 7;
		opacity: 0.3;
		animation: mv-flow 3.6s linear infinite;
	}
	.mv-head {
		fill: none;
		stroke: var(--thread);
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}

	.mv-sparkle {
		fill: var(--thread);
		transform-box: fill-box;
		transform-origin: center;
		animation: mv-twinkle 5s ease-in-out var(--delay) infinite both;
	}

	.mv-halo {
		position: absolute;
		border-radius: 50%;
		pointer-events: none;
	}
	.mv-halo-from {
		left: 30px;
		top: 80px;
		width: 120px;
		height: 120px;
		background: radial-gradient(closest-side, var(--color-background-inset) 55%, transparent);
	}
	.mv-halo-to {
		left: 316px;
		top: 50px;
		width: 180px;
		height: 180px;
		background: radial-gradient(
			closest-side,
			color-mix(in oklch, var(--thread) 14%, transparent),
			transparent
		);
		animation: mv-glow 7s ease-in-out infinite;
	}

	.mv :global(.mv-github) {
		position: absolute;
		left: 66px;
		top: 116px;
		width: 48px;
		height: 48px;
		color: var(--text);
		filter: url(#l-emboss);
	}
	.mv-dolly-wrap {
		position: absolute;
		left: 358px;
		top: 92px;
		width: 96px;
		height: 96px;
		filter: url(#l-emboss);
		animation: mv-bob 7s ease-in-out infinite;
	}
	.mv-dolly-wrap :global(.mv-dolly) {
		width: 100%;
		height: 100%;
		color: var(--text);
	}

	.mv-chip {
		position: absolute;
		top: 0;
		left: 0;
		offset-rotate: 0deg;
		offset-anchor: center;
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 3px 9px;
		border-radius: 999px;
		background: var(--color-background-default);
		box-shadow:
			0 0 0 1px color-mix(in oklch, var(--thread) 16%, transparent),
			0 6px 16px -8px rgb(0 0 0 / 0.2);
		font-family: var(--font-mono);
		font-size: 0.75rem;
		color: var(--muted);
		white-space: nowrap;
		animation: mv-travel 7.8s cubic-bezier(0.45, 0, 0.25, 1) var(--delay) infinite both;

		:global(svg) {
			width: 11px;
			height: 11px;
			color: var(--accent-text);
		}
	}

	@keyframes mv-draw {
		from {
			stroke-dashoffset: 1;
		}
		to {
			stroke-dashoffset: 0;
		}
	}
	@keyframes mv-flow {
		to {
			stroke-dashoffset: -18;
		}
	}
	@keyframes mv-travel {
		0% {
			offset-distance: 0%;
			opacity: 0;
			transform: scale(0.8);
		}
		12% {
			opacity: 1;
			transform: scale(1);
		}
		80% {
			opacity: 1;
			transform: scale(1);
		}
		100% {
			offset-distance: 100%;
			opacity: 0;
			transform: scale(0.6);
		}
	}
	@keyframes mv-twinkle {
		0%,
		100% {
			opacity: 0.05;
			scale: 0.6;
		}
		50% {
			opacity: 0.55;
			scale: 1;
		}
	}
	@keyframes mv-bob {
		0%,
		100% {
			translate: 0 0;
			rotate: 0deg;
		}
		50% {
			translate: 0 -2px;
			rotate: -1.5deg;
		}
	}
	@keyframes mv-glow {
		0%,
		100% {
			opacity: 0.85;
		}
		50% {
			opacity: 1;
		}
	}
</style>
