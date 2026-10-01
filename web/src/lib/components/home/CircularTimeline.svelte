<script lang="ts">
	import BookPlus from "$icon/book-plus";
	import GitFork from "$icon/git-fork";
	import Star from "$icon/star";
	import UserPlus from "$icon/user-plus";
	import { resolve } from "$app/paths";
	import { path } from "d3-path";
	import { arc } from "d3-shape";
	import { ElementSize, useIntersectionObserver } from "runed";
	import { onMount, type Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { deg } from "$lib/components/home/globe";
	import { PITCH, sphere as dotted, type Normal } from "$lib/components/home/halftone";
	import type * as ShTangledActorDefs from "$lib/api/lexicons/types/sh/tangled/actor/defs";
	import type * as ShTangledRepoDefs from "$lib/api/lexicons/types/sh/tangled/repo/defs";
	import type * as ShTangledFeedGetTimeline from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";

	type Kind = "star" | "fork" | "create" | "follow";

	type Token =
		| "background-default"
		| "background-muted"
		| "border-default"
		| "foreground-default"
		| "foreground-muted";

	interface Props {
		feed: ShTangledFeedGetTimeline.$output["feed"];
		clear?: HTMLElement;
		paused?: boolean;
		class?: string;
	}

	interface Run {
		text: string;
		did?: string;
	}

	interface Card {
		start: number;
		sweep: number;
		kind: Kind;
		runs: Run[];
	}

	interface RingSpec {
		shift: number;
		stride: number;
		opacity: number;
	}

	interface Ring {
		radius: number;
		turn: number;
		period: number;
		steps: number;
		margin: number;
		fade: string;
		shadow: string;
		line: string;
		icon: number;
		cards: Card[];
	}

	type Measure = (text: string, weight: number) => number;

	const CARD = {
		height: 46,
		gap: 8,
		corner: 8,
		pad: 9,
		icon: 28,
		iconCorner: 6,
		glyph: 16,
		shadow: 0.05
	};
	const LEAD = CARD.pad * 2 + CARD.icon + 1;
	const TEXT = {
		size: 12,
		char: 6.4,
		font: "InterVariable, system-ui, sans-serif",
		weight: { strong: 590, plain: 400 }
	};
	const RING = { rise: 0.36, min: 420, floor: 190, lowest: 48, margin: 16, speed: 54, fps: 30 };
	const CULL = { tick: 1000, pad: CARD.height };
	const RINGS: RingSpec[] = [
		{ shift: 0, stride: 1, opacity: 1 },
		{ shift: 5, stride: 3, opacity: 0.8 },
		{ shift: 2, stride: 7, opacity: 0.55 },
		{ shift: 8, stride: 1, opacity: 0.35 },
		{ shift: 4, stride: 3, opacity: 0.18 }
	];
	const EVENTS: Record<Kind, { icon: Component<SvelteHTMLElements["svg"]>; verb: string }> = {
		star: { icon: Star, verb: "starred" },
		fork: { icon: GitFork, verb: "forked" },
		create: { icon: BookPlus, verb: "created" },
		follow: { icon: UserPlus, verb: "followed" }
	};
	const SPHERE = {
		light: { x: 0, y: -0.45, z: 0.89 },
		from: 0.2,
		pitch: 2 * PITCH,
		dot: { min: PITCH * 0.06, max: PITCH * 0.44 }
	};
	const TAU = 2 * Math.PI;
	const DEGREES = 360;
	const APPEAR = { duration: 800, delay: 200, stagger: 180 };

	let { feed, clear, paused = false, class: className = "" }: Props = $props();

	const uid = $props.id();

	let root = $state<HTMLDivElement>();
	let turning = $state<HTMLDivElement[]>([]);
	let inView = $state(false);
	const size = new ElementSize(() => root);
	const clearSize = new ElementSize(() => clear);

	useIntersectionObserver(
		() => root,
		([entry]) => (inView = entry?.isIntersecting ?? false)
	);

	const inner = $derived.by(() => {
		const rise = size.height * RING.rise;
		return Math.max(((size.width / 2) ** 2 + rise ** 2) / (2 * rise), RING.min);
	});
	const cx = $derived(size.width / 2);

	const floor = $derived.by(() => {
		if (!root || !clear || !clearSize.width) return RING.floor;
		const outer = root.getBoundingClientRect();
		const box = clear.getBoundingClientRect();
		const half = Math.max(cx - (box.left - outer.left), box.right - outer.left - cx);
		const room = inner - CARD.height / 2 - RING.margin;
		const fit =
			size.height - inner - (box.bottom - outer.top) + Math.sqrt(room ** 2 - half ** 2);
		return Math.max(RING.lowest, Math.min(RING.floor, fit));
	});
	const cy = $derived(size.height - floor - inner);

	const shade = ({ x, y, z }: Normal) => {
		const { light } = SPHERE;
		const lit = x * light.x + y * light.y + z * light.z;
		return Math.min(1, Math.max(0, (1 - lit - SPHERE.from) / (1 - SPHERE.from)));
	};

	const sphere = $derived.by(() => {
		const radius = inner - CARD.height / 2 - RING.margin;
		if (!size.width || radius <= 0) return "";
		return dotted(
			size.width,
			size.height,
			{ x: cx, y: cy },
			radius,
			(normal) => {
				const t = shade(normal);
				return t > 0 ? SPHERE.dot.min + (SPHERE.dot.max - SPHERE.dot.min) * t : 0;
			},
			SPHERE.pitch
		);
	});

	let measure = $state<Measure>((text) => text.length * TEXT.char);
	onMount(() => {
		void document.fonts.ready.then(() => {
			const ctx = document.createElement("canvas").getContext("2d")!;
			measure = (text, weight) => {
				ctx.font = `${weight} ${TEXT.size}px ${TEXT.font}`;
				return ctx.measureText(text).width;
			};
		});
	});

	const describe = ({ event }: ShTangledFeedGetTimeline.TimelineItem) => {
		const verb = (kind: Kind, actor: Run, target: Run) => ({
			kind,
			runs: [actor, { text: ` ${EVENTS[kind].verb} ` }, target]
		});
		const user = ({
			did,
			handle
		}: Pick<ShTangledActorDefs.ProfileViewBasic, "did" | "handle">): Run => ({
			text: handle,
			did
		});
		const repo = ({ did, owner, slug }: ShTangledRepoDefs.RepoViewBasic): Run => ({
			text: `${owner.handle}/${slug}`,
			did
		});
		switch (event.$type) {
			case "sh.tangled.feed.getTimeline#followEvent":
				return verb("follow", user(event.actor), user(event.subject));
			case "sh.tangled.feed.getTimeline#starEvent":
				return verb("star", user(event.actor), repo(event.repo));
			default:
				return event.source
					? verb("fork", user(event.repo.owner), repo(event.source))
					: verb("create", user(event.repo.owner), repo(event.repo));
		}
	};

	const sized = $derived(
		feed.map((item) => {
			const { kind, runs } = describe(item);
			const text = runs.reduce(
				(sum, run) =>
					sum + measure(run.text, run.did ? TEXT.weight.strong : TEXT.weight.plain),
				0
			);
			return { kind, runs, width: LEAD + text + CARD.pad };
		})
	);

	const sector = (radius: number, sweep: number) =>
		arc().cornerRadius(CARD.corner)({
			innerRadius: radius - CARD.height / 2,
			outerRadius: radius + CARD.height / 2,
			startAngle: Math.PI,
			endAngle: Math.PI - sweep
		}) ?? "";

	const line = (radius: number) => {
		const p = path();
		p.arc(0, 0, radius, Math.PI / 2, 0, true);
		return p.toString();
	};

	const pack = (radius: number, shift: number, stride: number): Card[] => {
		const gap = CARD.gap / (radius - CARD.height / 2);
		const cards: Card[] = [];
		if (!sized.length) return cards;
		let used = 0;
		for (let i = 0; ; i++) {
			const { kind, runs, width } = sized[(i * stride + shift) % sized.length]!;
			const sweep = width / radius;
			if (used + sweep + gap > TAU) break;
			cards.push({ start: used, sweep, kind, runs });
			used += sweep + gap;
		}
		const slack = (TAU - used) / cards.length;
		return cards.map((card, i) => ({
			...card,
			start: card.start + i * slack,
			sweep: card.sweep + slack
		}));
	};

	const faded = (token: Token) =>
		`color-mix(in oklab, var(--color-${token}) var(--fade), var(--color-background-canvas))`;

	const rings = $derived(
		RINGS.map(({ shift, stride, opacity }, r): Ring => {
			const radius = inner + r * (CARD.height + CARD.gap);
			const period = (TAU * radius) / RING.speed;
			return {
				radius,
				turn: r % 2 ? DEGREES : -DEGREES,
				period,
				steps: Math.round(period * RING.fps),
				margin: deg((2 * RING.speed * CULL.tick) / 1000 / radius),
				fade: `${opacity * 100}%`,
				shadow: `drop-shadow(0 1px 1px rgb(0 0 0 / ${CARD.shadow * opacity}))`,
				line: line(radius),
				icon: deg((CARD.pad + CARD.icon / 2) / radius),
				cards: pack(radius, shift, stride)
			};
		})
	);

	const coverage = (radius: number): boolean[] => {
		const pad = CULL.pad + (TAU * radius) / DEGREES;
		return Array.from({ length: DEGREES }, (_, a) => {
			const angle = ((a + 0.5) * TAU) / DEGREES;
			const x = cx - radius * Math.sin(angle);
			const y = cy + radius * Math.cos(angle);
			return x > -pad && x < size.width + pad && y > -pad && y < size.height + pad;
		});
	};

	const progress = (ring: Ring, element?: HTMLElement) => {
		const time = Number(element?.getAnimations()[0]?.currentTime ?? 0);
		return (time / 1000 / ring.period) % 1;
	};

	const onscreen = (ring: Ring, covered: boolean[], turn: number, { start, sweep }: Card) => {
		const to = turn - deg(start) + ring.margin;
		for (let a = Math.floor(to - deg(sweep) - 2 * ring.margin); a <= to; a++)
			if (covered[((a % DEGREES) + DEGREES) % DEGREES]) return true;
		return false;
	};

	const same = (a: boolean[][], b: boolean[][]) =>
		a.length === b.length && a.every((row, r) => row.every((on, i) => on === b[r]![i]));

	const covered = $derived(rings.map(({ radius }) => coverage(radius)));

	let shown = $state<boolean[][]>([]);
	$effect(() => {
		if (!size.width) return;
		const update = () => {
			const next = rings.map((ring, r) => {
				const turn = ring.turn * progress(ring, turning[r]);
				return ring.cards.map((card) => onscreen(ring, covered[r]!, turn, card));
			});
			if (!same(next, shown)) shown = next;
		};
		update();
		if (!inView || paused) return;
		const id = setInterval(update, CULL.tick);
		return () => clearInterval(id);
	});
</script>

<div bind:this={root} class={["pointer-events-none overflow-hidden", className]}>
	{#if size.width}
		<svg class="absolute size-0" aria-hidden="true">
			<defs>
				{#each rings as ring, r (r)}
					<path id="{uid}-line-{r}" d={ring.line} />
				{/each}
			</defs>
		</svg>
		<svg
			width={size.width}
			height={size.height}
			class="absolute inset-0 opacity-35"
			aria-hidden="true"
		>
			<path d={sphere} class="fill-border-strong" />
		</svg>
		<div class="absolute inset-0 mask-b-from-70%">
			<div class="absolute" style:left="{cx}px" style:top="{cy}px" aria-hidden="true">
				{#each rings as ring, r (r)}
					<div
						class="appear absolute top-0 left-0"
						style:animation-duration="{APPEAR.duration}ms"
						style:animation-delay="{APPEAR.delay + r * APPEAR.stagger}ms"
					>
						<div
							bind:this={turning[r]}
							class={[
								"turning absolute top-0 left-0",
								(!inView || paused) && "paused"
							]}
							style:--fade={ring.fade}
							style:--turn="{ring.turn}deg"
							style:animation-duration="{ring.period}s"
							style:animation-timing-function="steps({ring.steps})"
						>
							{#each ring.cards as { start, sweep, kind, runs }, i (i)}
								{@const Icon = EVENTS[kind].icon}
								{#if shown[r]?.[i]}
									<svg
										class="absolute top-0 left-0 overflow-visible"
										width="1"
										height="1"
										style:transform="rotate({-deg(start)}deg)"
										style:filter={ring.shadow}
									>
										<path
											d={sector(ring.radius, sweep)}
											style:fill={faded("background-default")}
											style:stroke={faded("border-default")}
											stroke-width="1"
										/>
										<g
											transform="rotate({-ring.icon}) translate(0 {ring.radius})"
										>
											<rect
												x={-CARD.icon / 2}
												y={-CARD.icon / 2}
												width={CARD.icon}
												height={CARD.icon}
												rx={CARD.iconCorner}
												style:fill={faded("background-muted")}
											/>
											<g
												transform="translate({-CARD.glyph /
													2} {-CARD.glyph / 2})"
												style:color={faded("foreground-muted")}
											>
												<Icon width={CARD.glyph} height={CARD.glyph} />
											</g>
										</g>
										<text
											class="text-xs"
											style:fill={faded("foreground-muted")}
											dominant-baseline="central"
										>
											<textPath href="#{uid}-line-{r}" startOffset={LEAD}>
												{#each runs as run, k (k)}
													{#if run.did}
														<a
															href={resolve(`/${run.did}` as "/")}
															tabindex="-1"
															class="pointer-events-auto hover:underline"
															><tspan
																class="font-semibold"
																style:fill={faded(
																	"foreground-default"
																)}>{run.text}</tspan
															></a
														>
													{:else}
														<tspan>{run.text}</tspan>
													{/if}
												{/each}
											</textPath>
										</text>
									</svg>
								{/if}
							{/each}
						</div>
					</div>
				{/each}
			</div>
		</div>
	{/if}
</div>

<style>
	.appear {
		animation: appear ease-out backwards;
	}

	@keyframes appear {
		from {
			opacity: 0;
		}
	}

	.turning {
		animation: turn linear infinite;
	}

	.turning:hover,
	.turning.paused {
		animation-play-state: paused;
	}

	@keyframes turn {
		to {
			rotate: var(--turn);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.appear {
			animation: none;
		}

		.turning {
			animation-play-state: paused;
		}
	}
</style>
