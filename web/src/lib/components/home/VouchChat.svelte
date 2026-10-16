<script lang="ts">
	import { play } from "cuelume";
	import { useIntersectionObserver } from "runed";
	import { untrack } from "svelte";
	import { flip } from "svelte/animate";
	import { cubicOut } from "svelte/easing";
	import { prefersReducedMotion } from "svelte/motion";
	import { fade } from "svelte/transition";
	import RotateCcw from "$icon/rotate-ccw";
	import Button from "#lib/components/ui/Button.svelte";
	import ChatAvatar from "#lib/components/home/ChatAvatar.svelte";
	import ChatBubble from "#lib/components/home/ChatBubble.svelte";
	import ChatEvent from "#lib/components/home/ChatEvent.svelte";
	import type { ChatLine, ChatScript } from "#lib/components/home/chat.ts";

	interface Props {
		scripts: ChatScript[];
		class?: string;
	}

	let { scripts, class: className = "" }: Props = $props();

	const BOUNCE = { duration: 560, overshoot: 2.6, rise: 18, from: 0.35 };
	const FLIP = { duration: 380 };
	const IN_VIEW = 0.5;
	const THRESHOLDS = Array.from({ length: 21 }, (_, k) => k / 20);

	let root = $state<HTMLDivElement>();
	let seen = $state(0);
	useIntersectionObserver(
		() => root,
		([entry]) => (seen = entry?.intersectionRatio ?? 0),
		{ threshold: THRESHOLDS }
	);
	const volume = $derived(Math.min(1, seen / IN_VIEW));

	let pick = $state(0);
	let round = $state(0);
	let shown = $state(0);
	const { contact, label, cues } = $derived(scripts[pick]!);
	const done = $derived(round > 0 && shown === cues.length);

	const start = () => {
		pick =
			round === 0 ? Math.floor(Math.random() * scripts.length) : (pick + 1) % scripts.length;
		shown = 0;
		round += 1;
	};

	$effect(() => {
		if (round === 0 && (prefersReducedMotion.current || seen >= IN_VIEW)) untrack(start);
	});

	$effect(() => {
		if (round === 0) return;
		const cues = untrack(() => scripts[pick]!.cues);
		if (prefersReducedMotion.current) {
			shown = cues.length;
			return;
		}
		const timers = cues.map(({ at }, i) =>
			setTimeout(() => {
				shown = i + 1;
				if (volume > 0) play("open", { theme: "bubble", volume });
			}, at)
		);
		return () => timers.forEach(clearTimeout);
	});

	const lines = $derived(cues.slice(0, shown).map(({ line }) => line));
	const badge = $derived.by(() => {
		const line = lines.findLast((line) => line.kind === "event" && line.badge);
		return line?.kind === "event" ? line.icon : undefined;
	});

	const run = (line?: ChatLine) => (line?.kind === "message" ? line.side : line?.kind);
	const lastOfRun = (i: number) => run(lines[i + 1]) !== run(lines[i]);
	const startsRun = (i: number) => i > 0 && run(lines[i - 1]) !== run(lines[i]);

	const springy = (t: number) => {
		const s = BOUNCE.overshoot;
		const u = t - 1;
		return 1 + (s + 1) * u * u * u + s * u * u;
	};
	const bounce = (_: Element, { from }: { from: "left" | "right" | "center" }) =>
		prefersReducedMotion.current
			? { duration: 0 }
			: {
					duration: BOUNCE.duration,
					css: (t: number) => {
						const e = springy(t);
						const size = BOUNCE.from + (1 - BOUNCE.from) * e;
						return `transform-origin: bottom ${from}; transform: translateY(${(1 - e) * BOUNCE.rise}px) scale(${size}); opacity: ${Math.min(1, t * 4)}`;
					}
				};
	const origin = { sent: "right", received: "left", event: "center" } as const;
</script>

{#snippet avatar()}
	<ChatAvatar handle={contact} {badge} />
{/snippet}

<div bind:this={root} class="relative flex size-full flex-col overflow-hidden {className}">
	{#if done}
		<div
			class="absolute top-0 right-0 z-10 md:top-sm md:right-sm"
			in:fade={prefersReducedMotion.current ? { duration: 0 } : { delay: BOUNCE.duration }}
		>
			<Button
				variant="ghost"
				size="small"
				icon={RotateCcw}
				aria-label="Replay the chat"
				class="text-foreground-subtle opacity-60 transition-opacity hover:text-foreground-muted hover:opacity-100 focus-visible:opacity-100"
				onclick={() => {
					play("type", { theme: "press" });
					start();
				}}
			/>
		</div>
	{/if}
	<ol
		class="flex min-h-0 flex-1 flex-col gap-1.5 md:px-md md:py-lg"
		role="img"
		aria-label={label}
	>
		<li class="flex-1" aria-hidden="true"></li>
		{#each lines as line, i (`${round}-${i}`)}
			<li
				class={["flex shrink-0", line.kind === "event" ? "pt-md" : startsRun(i) && "pt-sm"]}
				in:bounce|global={{ from: origin[run(line)!] }}
				animate:flip={{
					duration: prefersReducedMotion.current ? 0 : FLIP.duration,
					easing: cubicOut
				}}
			>
				{#if line.kind === "event"}
					<ChatEvent
						icon={line.icon}
						actor={line.actor}
						action={line.action}
						target={line.target}
						tone={line.tone}
					/>
				{:else}
					<ChatBubble
						side={line.side}
						tail={lastOfRun(i)}
						avatar={line.side === "received" ? avatar : undefined}
					>
						{line.text}
					</ChatBubble>
				{/if}
			</li>
		{/each}
	</ol>
</div>
