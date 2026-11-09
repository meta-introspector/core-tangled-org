<script lang="ts">
	import { prefersReducedMotion } from "svelte/motion";
	import { reactorNames, type ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import { formatCount } from "#lib/format.ts";
	import { POP_DURATION, POP_EASING } from "#lib/motion/spring.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import NumberFlip from "#lib/components/ui/NumberFlip.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	interface Props {
		reaction: ReactionGroup;
		ontoggle?: () => void; // null for loggedout users
		pending?: boolean;
		failed?: boolean;
		onhold?: () => void;
		arrivals?: number;
	}

	let {
		reaction,
		ontoggle,
		pending = false,
		failed = false,
		onhold,
		arrivals = 0
	}: Props = $props();

	let chip = $state<HTMLSpanElement>();
	let popped = 0;
	$effect(() => {
		if (arrivals === popped) return;
		popped = arrivals;
		if (prefersReducedMotion.current) return;
		chip?.animate([{ scale: 0.8 }, { scale: 1 }], {
			duration: POP_DURATION * 2,
			easing: POP_EASING
		});
	});

	const HOLD = 500;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let held = false;

	const release = () => {
		clearTimeout(timer);
		timer = undefined;
	};

	const onpointerdown = (event: PointerEvent) => {
		held = false;
		if (!onhold || event.pointerType !== "touch") return;
		release();
		timer = setTimeout(() => {
			timer = undefined;
			held = true;
			onhold();
		}, HOLD);
	};

	const onclick = () => {
		if (held) {
			held = false;
			return;
		}
		ontoggle?.();
	};

	const title = $derived(reactorNames(reaction));
</script>

<span bind:this={chip} class="inline-flex">
	<Tooltip content="Something went wrong. Try again." disabled={!failed}>
		<Button
			data-testid="reactionChip"
			data-kind={reaction.kind}
			data-count={reaction.count}
			size="small"
			variant={failed ? "danger" : "default"}
			{title}
			disabled={pending}
			aria-pressed={reaction.isReacted}
			{onclick}
			{onpointerdown}
			onpointerup={release}
			onpointercancel={release}
			onpointerleave={release}
			class={reaction.isReacted && !failed
				? "border-background-info-emphasis/10 bg-background-info-subtle shadow-none hover:bg-background-info-subtle-hover dark:border-background-info-emphasis/30"
				: "shadow-none"}
		>
			<span class="typography-paragraph-large leading-none">{reaction.kind}</span>
			<span class="typography-paragraph-small leading-none"
				><NumberFlip value={reaction.count} format={formatCount} /></span
			>
		</Button>
	</Tooltip>
</span>
