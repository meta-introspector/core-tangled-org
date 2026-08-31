<script lang="ts">
	import { SvelteSet } from "svelte/reactivity";
	import PullDiffFileCard from "./PullDiffFileCard.svelte";
	import {
		fetchSides,
		type FileContentsResult,
		type PullDiff,
		type PullDiffDeps,
		type PullDiffFile
	} from "$lib/api/pullDiff";
	import type { Action } from "svelte/action";
	import type { DiffStyle } from "$lib/components/repo/pierre";

	interface Props {
		deps: PullDiffDeps;
		diff: PullDiff;
		diffStyle?: DiffStyle;
		allOpen?: boolean;
		stickyTop?: "page" | "viewport";
	}

	let { deps, diff, diffStyle = "unified", allOpen = true, stickyTop = "page" }: Props = $props();

	// the payload carries no line text, so each card's two sides are fetched on
	// demand as it nears the viewport, a few at a time. the caller wraps this
	// component in `{#key diff}`, so a new diff gets a fresh pool by teardown --
	// `blob()` takes no abort signal, and results of a torn-down pool go nowhere
	const CONCURRENCY = 6;
	// far enough ahead that a card is usually filled by the time it is scrolled to
	const LOOKAHEAD = "1500px 0px";

	const byKey = $derived(new Map(diff.files.map((file) => [file.key, file])));

	let entries = $state<Record<string, FileContentsResult>>({});
	let running = 0;
	const queue: PullDiffFile[] = [];
	// nothing renders from this, it only keeps a repeated intersection from
	// queueing the same file twice
	const started = new SvelteSet<string>();

	const pump = () => {
		while (running < CONCURRENCY && queue.length > 0) void fill(queue.shift() as PullDiffFile);
	};

	const fill = async (file: PullDiffFile) => {
		running++;
		entries[file.key] = await fetchSides(deps, diff.contents, file).catch(() => ({
			note: "Contents could not be loaded."
		}));
		running--;
		pump();
	};

	const want = (key: string) => {
		if (started.has(key)) return;
		started.add(key);
		const file = byKey.get(key);
		// a binary, submodule, oversize or over-the-ceiling file carries its note
		// already, there is nothing to fetch for it
		if (file?.sides) {
			queue.push(file);
			pump();
		}
	};

	// one observer for the whole list -- a card each would be hundreds of them.
	// built on first use, so it cannot race the cards' actions and never runs on
	// the server, where actions do not run at all
	let io: IntersectionObserver | undefined;
	const observer = () =>
		(io ??= new IntersectionObserver(
			(records) => {
				for (const record of records) {
					if (!record.isIntersecting) continue;
					// only the action observes, so every target is one of our cards
					const key = (record.target as HTMLElement).dataset.diffKey;
					if (key) want(key);
				}
			},
			{ rootMargin: LOOKAHEAD }
		));

	const observe: Action<HTMLElement> = (node) => {
		const active = observer();
		active.observe(node);
		return { destroy: () => active.unobserve(node) };
	};

	$effect(() => () => {
		io?.disconnect();
		io = undefined;
	});
</script>

<div class="space-y-4">
	{#each diff.files as file (file.key)}
		<PullDiffFileCard
			{file}
			contents={entries[file.key]}
			{diffStyle}
			open={allOpen}
			{stickyTop}
			{observe}
		/>
	{/each}
</div>
