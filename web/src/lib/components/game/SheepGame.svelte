<script lang="ts">
	import type { Snippet } from "svelte";
	import { twMerge } from "tailwind-merge";
	import { POP_DURATION, POP_EASING } from "$lib/motion/spring";
	import { SheepEngine, VIEW, type GameState, type Phase } from "./engine";
	import { readPalette, renderFrame, type Palette } from "./render";

	interface Props {
		debugPhase?: "night-idle" | "dead";
		class?: string;
		children?: Snippet;
	}

	let { debugPhase, class: className, children }: Props = $props();

	const HISCORE_KEY = "tangled:sheep-hiscore";

	const debugState = (kind: "night-idle" | "dead"): GameState => ({
		phase: kind === "dead" ? "dead" : "idle",
		score: kind === "dead" ? 12 : 0,
		night: kind === "night-idle",
		speed: 240,
		player: { y: VIEW.ground, vy: 0, frame: 0, grounded: true },
		obstacles: [
			{ kind: "standing", x: 300, counted: false },
			{ kind: "pair", x: 470, counted: false }
		],
		clouds: [
			{ x: 90, y: 34 },
			{ x: 320, y: 56 },
			{ x: 520, y: 28 }
		],
		stars: [
			{ x: 120, y: 40 },
			{ x: 250, y: 26 },
			{ x: 300, y: 70 },
			{ x: 430, y: 48 },
			{ x: 590, y: 62 }
		],
		groundOffset: 0
	});

	const engine = new SheepEngine();

	let wrapper: HTMLDivElement | undefined = $state();
	let canvas: HTMLCanvasElement | undefined = $state();
	let ctx: CanvasRenderingContext2D | null = null;
	let palette: Palette | null = null;
	let frameHandle = 0;
	let lastTime = 0;
	let popTimer: ReturnType<typeof setTimeout> | undefined;

	let enginePhase = $state<Phase>("idle");
	let engineScore = $state(0);
	let engineNight = $state(false);
	let paletteDark = $state(false);
	let hiScore = $state(0);
	let popped = $state(false);
	let reduceMotion = $state(false);
	let spoken = $state("");

	const staticView = $derived(debugPhase ? debugState(debugPhase) : null);
	const phase = $derived(staticView ? staticView.phase : enginePhase);
	const score = $derived(staticView ? staticView.score : engineScore);
	const night = $derived(staticView ? staticView.night : engineNight);
	const inverted = $derived(night && !paletteDark);

	const draw = () => {
		if (!canvas || !ctx || !palette) return;
		ctx.setTransform(canvas.width / VIEW.w, 0, 0, canvas.height / VIEW.h, 0, 0);
		renderFrame(ctx, staticView ?? engine.state, palette, { w: VIEW.w, h: VIEW.h });
	};

	const stopLoop = () => {
		if (frameHandle) cancelAnimationFrame(frameHandle);
		frameHandle = 0;
	};

	const step = (time: number) => {
		const dt = lastTime ? time - lastTime : 16;
		lastTime = time;
		engine.tick(dt);
		enginePhase = engine.state.phase;
		draw();
		frameHandle = engine.state.phase === "running" ? requestAnimationFrame(step) : 0;
	};

	const startLoop = () => {
		if (frameHandle || document.hidden) return;
		lastTime = 0;
		frameHandle = requestAnimationFrame(step);
	};

	const pop = () => {
		if (reduceMotion) return;
		popped = true;
		clearTimeout(popTimer);
		popTimer = setTimeout(() => (popped = false), POP_DURATION);
	};

	const saveHiScore = (value: number) => {
		if (value <= hiScore) return;
		hiScore = value;
		try {
			localStorage.setItem(HISCORE_KEY, String(value));
		} catch {
			void 0;
		}
	};

	engine.onScore = (value) => (engineScore = value);
	engine.onNightFlip = (value) => (engineNight = value);
	engine.onMilestone = () => pop();
	engine.onGameOver = (value) => {
		enginePhase = "dead";
		stopLoop();
		saveHiScore(value);
		spoken = `game over. ${value} sheep counted.`;
		draw();
	};

	const press = () => {
		if (staticView) return;
		if (engine.state.phase === "running") {
			engine.jumpPress();
		} else {
			spoken = "";
			engine.start();
		}
		enginePhase = engine.state.phase;
		engineScore = engine.state.score;
		engineNight = engine.state.night;
		if (engine.state.phase === "running") startLoop();
		else draw();
	};

	const release = () => {
		if (staticView) return;
		engine.jumpRelease();
	};

	const isJumpKey = (event: KeyboardEvent) =>
		event.code === "Space" || event.code === "ArrowUp" || event.key === " ";

	const targetsControl = (event: KeyboardEvent) =>
		event.target instanceof Element &&
		event.target.closest("a, button, input, textarea, select, [contenteditable]") !== null;

	const onKeydown = (event: KeyboardEvent) => {
		if (!isJumpKey(event) || targetsControl(event)) return;
		event.preventDefault();
		if (event.repeat) return;
		press();
	};

	const onKeyup = (event: KeyboardEvent) => {
		if (!isJumpKey(event) || targetsControl(event)) return;
		event.preventDefault();
		release();
	};

	$effect(() => {
		try {
			const stored = Number(localStorage.getItem(HISCORE_KEY));
			if (Number.isFinite(stored) && stored > 0) hiScore = stored;
		} catch {
			void 0;
		}
	});

	$effect(() => {
		const query = matchMedia("(prefers-reduced-motion: reduce)");
		reduceMotion = query.matches;
		const onChange = () => (reduceMotion = query.matches);
		query.addEventListener("change", onChange);
		return () => query.removeEventListener("change", onChange);
	});

	$effect(() => {
		if (!wrapper || !canvas) return;
		ctx = canvas.getContext("2d");
		palette = readPalette(wrapper);
		paletteDark = palette.dark;
		const resize = () => {
			if (!canvas || !wrapper) return;
			const rect = wrapper.getBoundingClientRect();
			const dpr = window.devicePixelRatio || 1;
			canvas.width = Math.max(1, Math.round(rect.width * dpr));
			canvas.height = Math.max(1, Math.round(rect.height * dpr));
			draw();
		};
		const observer = new ResizeObserver(resize);
		observer.observe(wrapper);
		resize();
		return () => observer.disconnect();
	});

	$effect(() => {
		if (staticView) return;
		const onVisibility = () => {
			if (document.hidden) stopLoop();
			else if (engine.state.phase === "running") startLoop();
		};
		window.addEventListener("keydown", onKeydown);
		window.addEventListener("keyup", onKeyup);
		document.addEventListener("visibilitychange", onVisibility);
		return () => {
			window.removeEventListener("keydown", onKeydown);
			window.removeEventListener("keyup", onKeyup);
			document.removeEventListener("visibilitychange", onVisibility);
		};
	});

	$effect(() => {
		if (!wrapper) return;
		const refresh = () => {
			if (!wrapper) return;
			palette = readPalette(wrapper);
			paletteDark = palette.dark;
			draw();
		};
		const query = matchMedia("(prefers-color-scheme: dark)");
		query.addEventListener("change", refresh);
		const observer = new MutationObserver(refresh);
		observer.observe(document.documentElement, {
			attributes: true,
			attributeFilter: ["data-theme"]
		});
		return () => {
			query.removeEventListener("change", refresh);
			observer.disconnect();
		};
	});

	$effect(() => () => {
		stopLoop();
		clearTimeout(popTimer);
	});
</script>

<div
	bind:this={wrapper}
	role="img"
	aria-label="counting sheep — a sheep runs across a field, jumping over other sheep. press space or tap to play"
	class={twMerge(
		"group relative w-full touch-none overflow-hidden transition-colors duration-200",
		inverted ? "night bg-foreground-default" : "bg-background-canvas",
		className
	)}
	style:aspect-ratio="16 / 5"
	onpointerdown={press}
	onpointerup={release}
>
	<canvas bind:this={canvas} aria-hidden="true" class="block size-full"></canvas>

	{#if children}
		<div class="pointer-events-none absolute inset-0">
			{@render children()}
		</div>
	{/if}

	<div class="pointer-events-none absolute inset-0 text-xs select-none">
		<div class="absolute top-2 right-3 flex items-center gap-2 tabular-nums">
			<span class="text-foreground-muted group-[.night]:text-background-canvas/60">
				HI {hiScore.toString().padStart(4, "0")}
			</span>
			<span
				class="inline-block text-foreground-default group-[.night]:text-background-canvas"
				style:transition="transform {POP_DURATION}ms {POP_EASING}"
				style:transform={popped ? "scale(1.25)" : "scale(1)"}
			>
				{score.toString().padStart(4, "0")}
			</span>
		</div>

		{#if phase === "idle"}
			<p
				class={twMerge(
					"absolute inset-x-0 top-1/2 text-center text-foreground-muted group-[.night]:text-background-canvas/70",
					reduceMotion ? "" : "animate-pulse"
				)}
			>
				press space or tap to play
			</p>
		{/if}

		{#if phase === "dead"}
			<p
				class="absolute inset-x-0 top-1/2 text-center text-foreground-default group-[.night]:text-background-canvas"
			>
				baa. {score} sheep counted — space to retry
			</p>
		{/if}
	</div>

	<p aria-live="polite" class="sr-only">{spoken}</p>
</div>
