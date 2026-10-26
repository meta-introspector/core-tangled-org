<script lang="ts">
	import Guide from "#lib/components/landing/selfhost/electronics/Guide.svelte";
	import Plate from "#lib/components/landing/selfhost/electronics/Plate.svelte";
	import Solid from "#lib/components/landing/selfhost/electronics/Solid.svelte";
	import Gloss from "#lib/components/landing/selfhost/electronics/Gloss.svelte";
	import Logo from "#lib/components/landing/selfhost/electronics/Logo.svelte";
	import { Insert } from "#lib/components/landing/selfhost/electronics/insert.svelte.ts";
	import {
		arched,
		centre,
		inset,
		rounded,
		sketch,
		span
	} from "#lib/components/landing/selfhost/electronics/iso.ts";
	import { Loop } from "#lib/components/landing/selfhost/electronics/loop.svelte.ts";

	interface Props {
		class?: string;
		/** Holds the animation still, e.g. while the drawing is hidden. */
		paused?: boolean;
		ontoggle?: (inserted: boolean) => void;
	}

	let { class: className = "", paused = false, ontoggle }: Props = $props();

	const VIEW = { cx: 355, cy: 270, scale: 1.75 };
	const BODY = { x0: 0, y0: 0, x1: 200, y1: 220, z0: 10, z1: 56, r: 18 };
	const PLINTH = { inset: 5, r: 14 };
	const DECK = { x0: 14, y0: 12, x1: 186, y1: 150, z0: BODY.z1, z1: 62, r: 10 };
	const SLOT = { x0: 36, x1: 164, y0: 50, y1: 70, r: 4 };
	const SEAM_Z = (BODY.z0 + BODY.z1) / 2;
	const GROOVES = [22, 164];
	const PORTS = { at: [40, 84], width: 36, height: 10, frame: { x0: 32, x1: 128, height: 20 } };
	const LED = { x0: 144, x1: 156, z0: 46, z1: 49 };
	const SWITCH_WIDTH = 24;
	const SWITCHES = [
		{ x0: 30, y0: 106, depth: 22, height: 4, travel: 8 },
		{ x0: 88, y0: 120, depth: 16, height: 2.5, travel: 0 },
		{ x0: 146, y0: 110, depth: 22, height: 4, travel: 0 }
	];
	const CART = { x0: 40, x1: 160, y0: 51, y1: 69, tall: 88, r: 9, sink: 38, lift: 58, bob: 5 };
	const LABEL = { inset: 10, bottom: 44, top: 82, r: 4 };
	const LOGO_SIZE = 24;
	const TIMING = { drop: 450, lift: 700, on: 160, off: 160 };

	const { at, face, block, extrude, polyline, seam, mark } = sketch(VIEW.cx, VIEW.cy, VIEW.scale);

	const onFront = (x0: number, z0: number, x1: number, z1: number, r: number, steps?: number) =>
		face("front", rounded(span(x0, z0, x1, z1), r, steps), BODY.y1);

	const plinth = block(inset({ ...BODY, z0: 0, z1: BODY.z0 }, PLINTH.inset), PLINTH.r, 6);
	const body = block(BODY, BODY.r, 6);
	const deck = block(DECK, DECK.r, 6);
	const slot = face("top", rounded(SLOT, SLOT.r), DECK.z1);
	const bodySeam = seam(rounded(BODY, BODY.r, 6), SEAM_Z);
	const grooves = GROOVES.map((x) =>
		polyline([
			[x, DECK.y1, BODY.z1],
			[x, BODY.y1, BODY.z1],
			[x, BODY.y1, BODY.z0]
		])
	);
	const half = (height: number) => [SEAM_Z - height / 2, SEAM_Z + height / 2] as const;
	const portFrame = (() => {
		const [z0, z1] = half(PORTS.frame.height);
		return onFront(PORTS.frame.x0, z0, PORTS.frame.x1, z1, PORTS.frame.height / 2, 6);
	})();
	const ports = PORTS.at.map((x) => {
		const [z0, z1] = half(PORTS.height);
		return onFront(x, z0, x + PORTS.width, z1, 5);
	});
	const pins = PORTS.at.map((x) => {
		const [z0, z1] = half(3);
		return onFront(x + 8, z0, x + PORTS.width - 8, z1, 1.5);
	});
	const led = onFront(LED.x0, LED.z0, LED.x1, LED.z1, 1.5);

	const insert = new Insert(TIMING);
	let svg = $state<SVGSVGElement>();
	const loop = new Loop(() => svg, { when: () => !paused });

	const breath = $derived(0.7 + 0.3 * Math.cos(loop.time * 3));

	const cart = $derived.by(() => {
		const base = DECK.z1 - CART.sink + insert.hang(loop.time, CART.lift, CART.bob);
		const [cx, cy] = centre(CART);
		return {
			shell: extrude(
				"front",
				arched(span(CART.x0, Math.max(base, DECK.z1), CART.x1, base + CART.tall), CART.r),
				CART.y0,
				CART.y1
			),
			label: face(
				"front",
				arched(
					span(
						CART.x0 + LABEL.inset,
						base + LABEL.bottom,
						CART.x1 - LABEL.inset,
						base + LABEL.top
					),
					LABEL.r
				),
				CART.y1
			),
			logo: mark("front", [cx, CART.y1, base + (LABEL.bottom + LABEL.top) / 2], LOGO_SIZE),
			guides:
				base > DECK.z1 + 6
					? [CART.x0 + 6, CART.x1 - 6].map((x) => [at(x, cy, base), at(x, cy, DECK.z1)])
					: []
		};
	});

	const switches = $derived(
		SWITCHES.map(({ x0, y0, depth, height, travel }) => {
			const y = y0 + insert.power.current * travel;
			return block(
				{
					x0,
					y0: y,
					x1: x0 + SWITCH_WIDTH,
					y1: y + depth,
					z0: DECK.z1,
					z1: DECK.z1 + height
				},
				3
			);
		})
	);
</script>

<Plate
	{insert}
	labels={{ insert: "Insert the Tangled cartridge", eject: "Eject the Tangled cartridge" }}
	bind:svg
	{ontoggle}
	class={className}
>
	<g class="stroke-foreground-subtle" stroke-width="1.25">
		<Solid shape={plinth} />
		<Solid shape={body} />
		<path d={bodySeam} fill="none" stroke-width="1" />
		<Gloss d={bodySeam} width={1} />
		{#each grooves as d, i (i)}
			<path {d} fill="none" stroke-width="1" />
		{/each}
		<path d={portFrame} class="sh-side" stroke-width="1" />
		<Gloss d={portFrame} width={1} />
		{#each ports as d, i (i)}
			<path {d} class="sh-hole" stroke-width="1" />
		{/each}
		{#each pins as d, i (i)}
			<path {d} class="sh-top" stroke-width="0.75" />
		{/each}
		<path
			d={led}
			class={insert.lit ? "fill-drawing-accent" : "sh-hole"}
			fill-opacity={insert.lit ? breath : 1}
			stroke-width="0.75"
		/>
		<Solid shape={deck} />
		<path d={slot} class="sh-hole" />
		<Gloss d={slot} />
	</g>

	{#each cart.guides as [from, to], i (i)}
		<Guide {from} {to} />
	{/each}

	<g class="stroke-drawing-accent-edge" stroke-width="1.25">
		<Solid shape={cart.shell} class="fill-drawing-accent" side="sh-accent-side">
			<path d={cart.label} class="fill-drawing-accent-recess" stroke="none" />
		</Solid>
		<Logo transform={cart.logo} />
	</g>

	<g class="stroke-foreground-subtle" stroke-width="1">
		{#each switches as shape, i (i)}
			<Solid {shape} />
		{/each}
	</g>
</Plate>
