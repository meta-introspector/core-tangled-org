<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/features/globe.css";
	import { on } from "svelte/events";
	import type { COBEOptions, Globe } from "cobe";
	import Server from "$icon/server";
	import { SpinningGlobe } from "#lib/components/landing/motion/spinning-globe.svelte.ts";
	import { getGuest } from "#lib/components/landing/guest.svelte.ts";
	import { Live } from "#lib/components/landing/live.svelte.ts";
	import { THEME_ATTRIBUTES } from "#lib/theme.ts";

	/*
	 * Run it at home: a glass earth of dotted land (cobe) inside a faint orbit ring, knots
	 * surfacing as they come round. Turns on its own; drag to spin it (the shared
	 * SpinningGlobe — momentum, tilt, reduced motion).
	 * The first spin marks the beat done.
	 */
	const SIZE = 291;

	/** Three knots, placed where their domains point, plus enough to keep a few in view. */
	const KNOTS = [
		{ host: "knot.axolotl.mx", lon: -99.13, lat: 19.43 },
		{ host: "knot.alpaca.pe", lon: -77.04, lat: -12.05 },
		{ host: "knot.komodo.ide", lon: 119.49, lat: -8.55 },
		{ host: "knot.puffin.is", lon: -21.94, lat: 64.15 },
		{ host: "knot.moose.ca", lon: -73.57, lat: 45.5 },
		{ host: "knot.lynx.fi", lon: 24.94, lat: 60.17 },
		{ host: "knot.kudu.za", lon: 18.42, lat: -33.92 },
		{ host: "knot.panda.cn", lon: 104.07, lat: 30.67 },
		{ host: "knot.kiwi.nz", lon: 174.78, lat: -41.29 }
	];

	const guest = getGuest();
	const live = new Live();
	const globe = new SpinningGlobe({ size: SIZE, centre: [-62, 12] });
	const markers = $derived(globe.place(KNOTS));

	type Palette = Pick<COBEOptions, "baseColor" | "mapBrightness">;

	let canvas: HTMLCanvasElement;
	let earth = $state.raw<Globe>();
	let palette = $state.raw<Palette>();
	let seen = $state(false);
	let drawn = $state(false);

	function theme(node: HTMLElement) {
		const read = () => {
			const style = getComputedStyle(node);
			const base = style.getPropertyValue("--globe-base").trim().split(/\s+/);
			palette = {
				baseColor: base.map((c) => Number(c) / 255) as [number, number, number],
				mapBrightness: Number(style.getPropertyValue("--globe-map"))
			};
		};
		read();
		const mo = new MutationObserver(read);
		mo.observe(document.documentElement, { attributeFilter: THEME_ATTRIBUTES });
		const off = on(matchMedia("(prefers-color-scheme: dark)"), "change", read);
		return () => {
			mo.disconnect();
			off();
		};
	}

	const view = ([lambda, phi]: [number, number]) => ({
		phi: ((lambda - 90) * Math.PI) / 180,
		theta: (-phi * Math.PI) / 180
	});

	/** The stage's width: the ring's 340px square zooms down to fit a narrower one. */
	let width: number | undefined = $state();

	// Read in the observer, applied the next frame: zooming inside the observer's delivery
	// trips Safari's "ResizeObserver loop" error while the window is being resized.
	function measure(node: HTMLElement) {
		let frame = 0;
		const ro = new ResizeObserver(([entry]) => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => (width = entry.contentRect.width));
		});
		ro.observe(node);
		return () => {
			cancelAnimationFrame(frame);
			ro.disconnect();
		};
	}

	let el: HTMLDivElement;
	$effect(() => globe.attach(el));

	$effect(() => {
		if (live.running) seen = true;
	});

	$effect(() => {
		if (!seen) return;
		let gone = false;
		let timer: ReturnType<typeof setTimeout> | undefined;
		let made: Globe | undefined;
		import("cobe").then(({ default: createGlobe }) => {
			if (gone || !palette) return;
			const size = canvas.clientWidth;
			made = createGlobe(canvas, {
				...palette,
				...view(globe.rotation),
				width: size,
				height: size,
				devicePixelRatio: Math.min(devicePixelRatio, 2),
				scale: 1.25,
				dark: 1,
				diffuse: 1.2,
				mapSamples: 30000,
				markerColor: [0, 0, 0],
				glowColor: [0, 0, 0]
			});
			earth = made;
			timer = setTimeout(() => {
				made?.update({});
				drawn = true;
			}, 200);
		});
		return () => {
			gone = true;
			clearTimeout(timer);
			made?.destroy();
			earth = undefined;
		};
	});

	$effect(() => earth?.update({ ...palette, ...view(globe.rotation) }));

	// Spin only while the globe is live: on screen, in a visible tab and in its open beat.
	$effect(() => {
		if (live.running || globe.dragging) return globe.spin();
	});

	$effect(() => {
		if (!globe.dragging || guest.done.has("home")) return;
		guest.markDone("home");
		guest.ev("home", "you", "spun the federation", {
			sub: `${KNOTS.length} knots, on every continent`
		});
	});
</script>

<div class="gl" {@attach measure} {@attach live.watch}>
	<div class="gl-fit" style:zoom={width ? Math.min(1, width / 340) : undefined}>
		<span class="gl-ring rim" aria-hidden="true"></span>
		<div
			bind:this={el}
			class="gl-earth"
			data-dragging={globe.dragging || undefined}
			style:width="{SIZE}px"
			style:height="{SIZE}px"
			role="img"
			aria-label="A globe turning slowly, with self-hosted knots around the world: {KNOTS.map(
				(k) => k.host
			).join(', ')}. Drag to spin it."
		>
			<div class="gl-sphere" aria-hidden="true" {@attach theme}>
				<canvas bind:this={canvas} data-drawn={drawn || undefined}></canvas>
			</div>

			{#each markers as m (m.host)}
				<div
					aria-hidden="true"
					class="gl-knot at"
					style:--x="{m.x}px"
					style:--y="{m.y}px"
					style:opacity={m.front}
					style:visibility={m.front > 0 ? "visible" : "hidden"}
				>
					<span class="gl-dot"></span>
					<span
						class="gl-tag glass rim"
						style:opacity={m.facing}
						style:translate="-50% calc(-100% - 10px + {(1 - m.facing) * 4}px)"
					>
						<Server aria-hidden="true" />{m.host}
					</span>
				</div>
			{/each}
		</div>
	</div>
</div>
