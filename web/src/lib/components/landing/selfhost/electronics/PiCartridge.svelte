<script lang="ts">
	import Guide from "#lib/components/landing/selfhost/electronics/Guide.svelte";
	import Plate from "#lib/components/landing/selfhost/electronics/Plate.svelte";
	import Solid from "#lib/components/landing/selfhost/electronics/Solid.svelte";
	import Gloss from "#lib/components/landing/selfhost/electronics/Gloss.svelte";
	import Logo from "#lib/components/landing/selfhost/electronics/Logo.svelte";
	import { Insert } from "#lib/components/landing/selfhost/electronics/insert.svelte.ts";
	import {
		centre,
		circle,
		facingChain,
		near,
		paintOrder,
		rounded,
		sketch,
		type Pt
	} from "#lib/components/landing/selfhost/electronics/iso.ts";
	import {
		BOARD,
		HOLES,
		LOGO,
		RIDGES,
		board,
		cartridge,
		type Mark,
		type Part
	} from "#lib/components/landing/selfhost/electronics/pi.ts";
	import { Loop } from "#lib/components/landing/selfhost/electronics/loop.svelte.ts";

	interface Props {
		class?: string;
		/** Holds the animation still, e.g. while the drawing is hidden. */
		paused?: boolean;
		ontoggle?: (inserted: boolean) => void;
	}

	let { class: className = "", paused = false, ontoggle }: Props = $props();

	const VIEW = { cx: 393, cy: 336, scale: 4.6 };
	const HOLE = { outer: 3, inner: 1.35 };
	const PIN_WIDTH = 0.64;
	const LIFT = 16;
	const BOB = 2.4;
	const BLINK_RATE = 5;
	const TIMING = { drop: 450, lift: 700 };

	const { at, coord, face, block, mark } = sketch(VIEW.cx, VIEW.cy, VIEW.scale);

	const radiusOf = (p: Part) =>
		p.id === "cartridge" ? 1.6 : Math.min(0.8, 0.25 * Math.min(p.x1 - p.x0, p.y1 - p.y0));
	const solidOf = (p: Part) => block(p, radiusOf(p));
	const axisOf = (p: Part, z0: number, z1: number) => {
		const [x, y] = centre(p);
		return [at(x, y, z0), at(x, y, z1)] as const;
	};

	const markPath = (p: Part, m: Mark) =>
		face(
			m.face,
			m.face === "top" ? m.points : m.points.map(([u, v]): Pt => [u, p.z0 + v]),
			near(p, m.face)
		);

	const ridgesOf = (p: Part) => {
		const chain = facingChain(rounded(p, radiusOf(p)));
		const near = p.y0 + RIDGES.reach;
		const far = p.y1 - RIDGES.reach;
		const ends: Pt[][] = [
			[...chain.filter(([, y]) => y < near), [p.x1, near]],
			[[p.x1, far], ...chain.filter(([, y]) => y > far)]
		];
		return ends.flatMap((run) =>
			RIDGES.at.map((v) => {
				const z = p.z0 + v;
				const upper = run.map(([x, y]) => coord(x, y, z + RIDGES.depth));
				const lower = run.toReversed().map(([x, y]) => coord(x, y, z));
				return `M${upper.join(" L")} L${lower.join(" L")} Z`;
			})
		);
	};

	const logoOf = (shell: Part) =>
		mark("side", [shell.x1, centre(shell)[1], shell.z0 + LOGO.v], LOGO.size);

	const slab = block(BOARD, BOARD.r, 8);
	const holes = HOLES.flatMap((hole) =>
		[HOLE.outer, HOLE.inner].map((r) => face("top", circle(hole, r, 24), BOARD.z1))
	);
	const parts = board();

	const insert = new Insert(TIMING);
	let svg = $state<SVGSVGElement>();
	const loop = new Loop(() => svg, { when: () => !paused });

	const busy = $derived(insert.lit && Math.floor(loop.time * BLINK_RATE) % 3 !== 0);
	const ordered = $derived(
		paintOrder([...parts, ...cartridge(insert.hang(loop.time, LIFT, BOB))])
	);
	const lit = (p: Part) =>
		(p.id === "led-power" && insert.lit) || (p.id === "led-activity" && busy);
</script>

{#snippet rod(part: Part)}
	{@const [[ax, ay], [bx, by]] = axisOf(part, part.z0, part.z1)}
	<line
		x1={ax}
		y1={ay}
		x2={bx}
		y2={by}
		class="stroke-foreground-subtle"
		stroke-width={PIN_WIDTH * VIEW.scale + 1.2}
	/>
	<line
		x1={ax}
		y1={ay}
		x2={bx}
		y2={by}
		class="stroke-background-canvas"
		stroke-width={PIN_WIDTH * VIEW.scale - 0.6}
	/>
{/snippet}

{#snippet guide(part: Part)}
	{@const [from, to] = axisOf(part, part.z1, part.z0 + 1)}
	{#if from[1] < to[1] - 10}
		<Guide {from} {to} />
	{/if}
{/snippet}

{#snippet component(part: Part)}
	<g class="stroke-foreground-subtle" stroke-width={part.fine ? 0.6 : 1}>
		<Solid
			shape={solidOf(part)}
			class={lit(part) ? "fill-drawing-accent" : "sh-top"}
			side={lit(part) ? "sh-accent-side" : "sh-side"}
		>
			{#each part.marks ?? [] as m, i (i)}
				<path
					d={markPath(part, m)}
					class={m.recess || m.face !== "top" ? "sh-hole" : "sh-top"}
					stroke-width="0.6"
				/>
			{/each}
		</Solid>
	</g>
{/snippet}

{#snippet shell(part: Part)}
	<g class="stroke-drawing-accent-edge" stroke-width="1.25">
		<Solid shape={solidOf(part)} class="fill-drawing-accent" side="sh-accent-side">
			{#each part.marks ?? [] as m, i (i)}
				<path
					d={markPath(part, m)}
					class={m.recess ? "fill-drawing-accent-recess" : "fill-drawing-accent-edge"}
					stroke="none"
				/>
			{/each}
			{#each ridgesOf(part) as d (d)}
				<path {d} class="fill-drawing-accent-edge" stroke="none" />
			{/each}
		</Solid>
	</g>
	<Logo transform={logoOf(part)} />
{/snippet}

<Plate
	{insert}
	labels={{ insert: "Insert the Tangled cartridge", eject: "Eject the Tangled cartridge" }}
	bind:svg
	{ontoggle}
	class={className}
>
	<g class="stroke-foreground-subtle" stroke-width="1.25">
		<Solid shape={slab} />
	</g>
	<g class="sh-hole stroke-foreground-subtle" stroke-width="0.75">
		{#each holes as d, i (i)}
			<path {d} />
			<Gloss {d} width={0.75} />
		{/each}
	</g>

	{#each ordered as part (part.id)}
		{#if part.kind === "rod"}
			{@render rod(part)}
		{:else if part.kind === "guide"}
			{@render guide(part)}
		{:else if part.id === "cartridge"}
			{@render shell(part)}
		{:else}
			{@render component(part)}
		{/if}
	{/each}
</Plate>
