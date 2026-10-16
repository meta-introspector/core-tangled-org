<script lang="ts">
	import { play } from "cuelume";
	import { untrack } from "svelte";
	import createGlobe, { type COBEOptions, type Globe } from "cobe";
	import Server from "$icon/server";
	import {
		along,
		distanceKm,
		pingMs,
		project,
		unproject,
		type GlobePoint
	} from "#lib/components/home/globe.ts";
	import type { KnotPin } from "#lib/components/home/content.ts";
	import { Loop } from "#lib/motion/loop.svelte.ts";

	interface Props {
		pins: KnotPin[];
		orbit?: string;
		size?: number;
		class?: string;
	}

	let {
		pins,
		orbit = "everything ✦ everywhere ✦ all at once",
		size = 420,
		class: className = ""
	}: Props = $props();

	const TILT = 0.28;
	const TIP = 0.6;
	const PHI = (3 * Math.PI) / 2 + (40 * Math.PI) / 180;
	const SPEED = 0.17;
	const SCALE = 0.9;
	const RING = 0.46;
	const FRONT = 0.3;
	const LINKS = 3;
	const MARKER_SIZE = 0.04;
	const COBE = {
		scale: SCALE,
		diffuse: 1.2,
		mapSamples: 9000,
		mapBaseBrightness: 0,
		markerElevation: 0,
		arcHeight: 0.18,
		arcWidth: 0.6
	};

	let root: HTMLDivElement | undefined = $state();
	const loop = new Loop(() => root, { threshold: 0 });
	let cursor = $state<{ x: number; y: number } | null>(null);

	const radius = $derived(size * 0.4 * SCALE);
	const ring = $derived(size * RING);
	let turned = $state({ phi: 0, theta: 0 });
	let drag = $state<{ x: number; y: number; phi: number; theta: number } | null>(null);
	const phi = $derived(PHI + loop.time * SPEED + turned.phi);
	const theta = $derived(TILT + turned.theta);

	const toScreen = (point: GlobePoint) => {
		const p = project(point, phi, theta);
		return { x: size / 2 + p.x * radius, y: size / 2 + p.y * radius, depth: p.depth };
	};

	const projected = $derived(
		pins.map((pin) => {
			const { x, y, depth } = toScreen(pin);
			return { pin, x, y, front: depth > FRONT };
		})
	);

	const onGlobe = $derived(
		!drag && cursor && Math.hypot(cursor.x - size / 2, cursor.y - size / 2) <= radius
			? cursor
			: null
	);

	const pings = $derived.by(() => {
		if (!onGlobe) return [];
		const here = unproject(
			(onGlobe.x - size / 2) / radius,
			(onGlobe.y - size / 2) / radius,
			phi,
			theta
		);
		return projected
			.filter(({ front }) => front)
			.map(({ pin }) => ({ pin, km: distanceKm(pin, here) }))
			.sort((a, b) => a.km - b.km)
			.slice(0, LINKS)
			.map(({ pin, km }) => {
				const label = toScreen(along(pin, here, 0.6));
				return { host: pin.host, pin, here, label, ms: pingMs(km) };
			});
	});

	let linked = new Set<string>();
	$effect(() => {
		const hosts = new Set(pings.map((ping) => ping.host));
		if ([...hosts].some((host) => !linked.has(host))) play("type", { theme: "press" });
		linked = hosts;
	});

	const local = (event: PointerEvent) => {
		const rect = root!.getBoundingClientRect();
		return {
			x: ((event.clientX - rect.left) / rect.width) * size,
			y: ((event.clientY - rect.top) / rect.height) * size
		};
	};

	const onPointer = (event: PointerEvent) => {
		if (!root) return;
		cursor = local(event);
		if (!drag) return;
		turned = {
			phi: drag.phi + (cursor.x - drag.x) / radius,
			theta: Math.max(-TIP, Math.min(TIP, drag.theta + (cursor.y - drag.y) / radius))
		};
	};

	const grab = (event: PointerEvent) => {
		if (!root || event.button !== 0) return;
		const at = local(event);
		if (Math.hypot(at.x - size / 2, at.y - size / 2) > radius) return;
		root.setPointerCapture(event.pointerId);
		drag = { ...at, ...turned };
	};

	const release = (event: PointerEvent) => {
		if (!drag) return;
		root?.releasePointerCapture(event.pointerId);
		drag = null;
	};

	type Rgb = [number, number, number];

	const rgb = (css: string): Rgb => {
		const ctx = document.createElement("canvas").getContext("2d");
		if (!ctx) return [0, 0, 0];
		ctx.fillStyle = css;
		ctx.fillRect(0, 0, 1, 1);
		const [r = 0, g = 0, b = 0] = ctx.getImageData(0, 0, 1, 1).data;
		return [r / 255, g / 255, b / 255];
	};

	const backdrop = (el: HTMLElement): Rgb => {
		for (let node: HTMLElement | null = el; node; node = node.parentElement) {
			const bg = getComputedStyle(node).backgroundColor;
			if (bg && bg !== "transparent" && !/^rgba\(.*,\s*0\)$/.test(bg)) return rgb(bg);
		}
		return [1, 1, 1];
	};

	const token = (name: string, fallback: Rgb): Rgb => {
		const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
		return value ? rgb(value) : fallback;
	};

	const palette = (
		el: HTMLElement
	): Pick<
		COBEOptions,
		"dark" | "baseColor" | "mapBrightness" | "markerColor" | "glowColor" | "arcColor"
	> => {
		const bg = backdrop(el);
		const dark = 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2] < 0.4;
		return {
			dark: dark ? 0.85 : 0,
			baseColor: dark ? [0.45, 0.45, 0.45] : [1, 1, 1],
			mapBrightness: dark ? 3.5 : 4,
			markerColor: token("--color-background-info-emphasis", [0.4, 0.38, 0.96]),
			arcColor: token("--color-foreground-subtle", [0.6, 0.6, 0.6]),
			glowColor: bg
		};
	};

	let instance: Globe | undefined = $state();

	const globe = (canvas: HTMLCanvasElement) => {
		const made = untrack(() =>
			createGlobe(canvas, {
				...palette(canvas),
				devicePixelRatio: Math.min(2, window.devicePixelRatio || 1),
				width: size,
				height: size,
				phi,
				theta,
				...COBE
			})
		);
		instance = made;
		const recolour = () => made.update(palette(canvas));
		const scheme = window.matchMedia("(prefers-color-scheme: dark)");
		scheme.addEventListener("change", recolour);
		const themed = new MutationObserver(recolour);
		themed.observe(document.documentElement, {
			attributes: true,
			attributeFilter: ["data-theme"]
		});
		return () => {
			themed.disconnect();
			scheme.removeEventListener("change", recolour);
			made.destroy();
			instance = undefined;
		};
	};

	$effect(() => {
		instance?.update({
			markers: pins.map((pin) => ({ location: [pin.lat, pin.lon], size: MARKER_SIZE }))
		});
	});

	$effect(() => {
		instance?.update({
			arcs: pings.map(({ pin, here }) => ({
				from: [pin.lat, pin.lon],
				to: [here.lat, here.lon]
			}))
		});
	});

	$effect(() => {
		instance?.update({ phi, theta });
	});
</script>

<div
	bind:this={root}
	class="relative shrink-0 touch-pan-y {drag
		? 'cursor-grabbing'
		: onGlobe
			? 'cursor-grab'
			: ''} {className}"
	style:width="{size}px"
	style:height="{size}px"
	role="presentation"
	onpointermove={onPointer}
	onpointerdown={grab}
	onpointerup={release}
	onpointercancel={release}
	onpointerleave={() => (cursor = null)}
>
	<div class="absolute inset-0" aria-hidden="true">
		<canvas {@attach globe} style:width="{size}px" style:height="{size}px"></canvas>
	</div>

	<svg
		class="pointer-events-none absolute inset-0 size-full overflow-visible"
		viewBox="0 0 {size} {size}"
		aria-hidden="true"
	>
		<defs>
			<path
				id="knot-orbit"
				d="M {size / 2 - ring} {size / 2} A {ring} {ring} 0 0 0 {size / 2 + ring} {size /
					2}"
			/>
		</defs>
		<text
			class="fill-foreground-default text-[15px] font-semibold tracking-wide"
			style:letter-spacing="0.04em"
			text-anchor="middle"
		>
			<textPath href="#knot-orbit" startOffset="50%">{orbit}</textPath>
		</text>

		{#if onGlobe}
			<circle
				cx={onGlobe.x}
				cy={onGlobe.y}
				r="4"
				class="fill-background-default stroke-foreground-default"
				stroke-width="1.5"
			/>
		{/if}
	</svg>

	{#each projected as { pin, x, y, front } (pin.host)}
		<div
			class="pointer-events-none absolute top-0 left-0"
			style:transform="translate3d({x}px, {y}px, 0)"
		>
			<span
				class="absolute bottom-3 left-0 flex origin-bottom-left items-center gap-2xs rounded-full border border-border-default bg-background-default py-0.5 pr-xs pl-1 typography-monospace-small whitespace-nowrap text-foreground-default shadow-small transition-[scale,opacity] ease-spring motion-reduce:transition-none {front
					? 'scale-100 opacity-100 duration-[600ms,200ms]'
					: 'scale-50 opacity-0 duration-[300ms,150ms]'}"
			>
				<Server class="size-3 text-foreground-muted" aria-hidden="true" />
				{pin.host}
			</span>
		</div>
	{/each}

	{#each pings as ping (ping.host)}
		<span
			class="pointer-events-none absolute top-0 left-0 -translate-1/2 rounded-full bg-background-inset px-1.5 typography-monospace-small text-foreground-muted"
			style:left="{ping.label.x}px"
			style:top="{ping.label.y}px"
		>
			{ping.ms} ms
		</span>
	{/each}
</div>
