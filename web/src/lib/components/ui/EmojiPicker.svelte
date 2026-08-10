<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const emojiPicker = tv({
		slots: {
			root: "flex max-h-[min(22rem,calc(100dvh-1rem))] w-78 max-w-[calc(100vw-1rem)] flex-col scrollbar-thin scrollbar-gutter-stable",
			search: "shrink-0 border-b border-border-default p-2",
			scroller: "min-h-0 flex-1 overflow-y-auto overscroll-contain",
			section: "emoji-section",
			heading:
				"sticky top-0 z-10 bg-background-default p-1 px-2 typography-paragraph-small font-medium text-foreground-muted",
			grid: "grid grid-cols-9 p-1",
			cell: "flex h-8 w-full cursor-pointer items-center justify-center rounded-sm text-lg/none transition-colors hover:bg-background-subtle disabled:cursor-not-allowed disabled:opacity-50 aria-selected:bg-background-info-subtle data-active:bg-background-subtle",
			status: "px-2 py-6 text-center typography-paragraph-small text-foreground-muted"
		}
	});
</script>

<script lang="ts">
	import { tick } from "svelte";
	import { browser } from "$app/environment";
	import Search from "$icon/search";
	import Input from "./Input.svelte";
	import { loadEmoji, searchEmoji, type Emoji, type EmojiSection } from "$lib/emoji/emoji";

	interface Props {
		onpick: (char: string) => void;
		/** emoji to mark as already chosen, e.g. the reactions the viewer left */
		selected?: string[];
		/** the row pinned above the sections */
		frequent?: string[];
		frequentLabel?: string;
		/** a pick is in flight; the grid stays readable but refuses another */
		busy?: boolean;
		onclose?: () => void;
		autofocus?: boolean;
		class?: string;
	}

	let {
		onpick,
		selected = [],
		frequent = [],
		frequentLabel = "Frequently used",
		busy = false,
		onclose,
		autofocus = false,
		class: className
	}: Props = $props();

	const COLUMNS = 9;
	const ROW_HEIGHT = 32;
	const HEADING_HEIGHT = 32;

	const rawId = $props.id();
	const listId = `${rawId}-list`;
	const cellId = (index: number) => `${rawId}-emoji-${index}`;

	let sections = $state<EmojiSection[]>([]);
	let loading = $state(true);
	let search = $state("");
	let activeIndex = $state(0);
	// only keyboard navigation scrolls the grid: doing it on hover yanks the cell out from
	// under the pointer
	let scrollActiveIntoView = false;

	let scrollerEl = $state<HTMLElement>();
	let searchEl = $state<HTMLInputElement>();

	if (browser) {
		void loadEmoji().then((loaded) => {
			sections = loaded;
			loading = false;
		});
	}

	const classes = emojiPicker();

	const needle = $derived(search.trim().toLowerCase());
	const results = $derived(needle === "" ? [] : searchEmoji(sections, needle));
	const selectedSet = $derived(new Set(selected));

	const byChar = $derived(
		new Map(sections.flatMap((section) => section.emojis).map((emoji) => [emoji.char, emoji]))
	);
	// the frequent row renders before the dataset lands, so an unknown char stands for itself
	const frequentEmojis = $derived(
		frequent.map((char) => byChar.get(char) ?? { char, label: char, tags: [] })
	);

	const view = $derived.by<EmojiSection[]>(() => {
		if (needle !== "") return [{ key: "results", label: "", emojis: results }];
		return [
			...(frequentEmojis.length
				? [{ key: "frequent", label: frequentLabel, emojis: frequentEmojis }]
				: []),
			...sections
		];
	});

	// `start` gives every cell a flat index for the keyboard, and `height` lets a section that
	// has never painted still take up the right amount of scroll
	const blocks = $derived.by(() => {
		let start = 0;
		return view.map((section) => {
			const block = {
				...section,
				start,
				height:
					Math.ceil(section.emojis.length / COLUMNS) * ROW_HEIGHT +
					(section.label ? HEADING_HEIGHT : 0)
			};
			start += section.emojis.length;
			return block;
		});
	});

	const flat = $derived(blocks.flatMap((block) => block.emojis));

	const setActive = (index: number, fromKeyboard: boolean) => {
		activeIndex = index;
		scrollActiveIntoView = fromKeyboard;
	};

	// clamping rather than wrapping: an emoji grid is a map, and ArrowRight on the last cell
	// jumping back to 😀 loses your place in it
	const move = (delta: number) => {
		if (flat.length === 0) return;
		setActive(Math.min(Math.max(activeIndex + delta, 0), flat.length - 1), true);
	};

	const pick = (emoji: Emoji) => {
		if (busy) return;
		onpick(emoji.char);
	};

	const onSearchInput = (event: Event) => {
		search = (event.currentTarget as HTMLInputElement).value;
		setActive(0, true);
	};

	const onKeydown = (event: KeyboardEvent) => {
		switch (event.key) {
			case "ArrowRight":
				event.preventDefault();
				move(1);
				break;
			case "ArrowLeft":
				event.preventDefault();
				move(-1);
				break;
			case "ArrowDown":
				event.preventDefault();
				move(COLUMNS);
				break;
			case "ArrowUp":
				event.preventDefault();
				move(-COLUMNS);
				break;
			case "Home":
				event.preventDefault();
				setActive(0, true);
				break;
			case "End":
				event.preventDefault();
				setActive(flat.length - 1, true);
				break;
			case "Enter": {
				// a bare Enter in a form would submit it, whether or not a cell is active
				event.preventDefault();
				const emoji = flat[activeIndex];
				if (emoji) pick(emoji);
				break;
			}
			case "Escape":
				event.preventDefault();
				onclose?.();
				break;
		}
	};

	$effect(() => {
		if (!autofocus || loading) return;
		void tick().then(() => searchEl?.focus());
	});

	$effect(() => {
		// read both up front: a value only read inside the tick() callback below is read too
		// late to count as a dependency, and the effect would then never run again
		const index = activeIndex;
		const scroller = scrollerEl;
		if (!scrollActiveIntoView || !scroller || index < 0) return;
		void tick().then(() => {
			scroller
				.querySelector(`#${CSS.escape(cellId(index))}`)
				?.scrollIntoView({ block: "nearest" });
		});
	});
</script>

<div class={classes.root({ class: className })}>
	<div class={classes.search()}>
		<Input
			bind:element={searchEl}
			type="text"
			size="small"
			value={search}
			oninput={onSearchInput}
			onkeydown={onKeydown}
			placeholder="Search emoji…"
			iconLeft={Search}
			autocomplete="off"
			spellcheck="false"
			role="combobox"
			aria-expanded="true"
			aria-controls={listId}
			aria-activedescendant={flat.length > 0 ? cellId(activeIndex) : undefined}
			aria-label="Search emoji"
		/>
	</div>

	<div
		bind:this={scrollerEl}
		id={listId}
		role="listbox"
		aria-label="Emoji"
		class={classes.scroller()}
	>
		{#each blocks as block (block.key)}
			<section
				class={classes.section()}
				role="group"
				aria-label={block.label || "Results"}
				style="contain-intrinsic-size: auto {block.height}px"
			>
				{#if block.label}
					<h3 class={classes.heading()}>{block.label}</h3>
				{/if}
				<div role="presentation" class={classes.grid()}>
					{#each block.emojis as emoji, offset (emoji.char)}
						{@const index = block.start + offset}
						<button
							id={cellId(index)}
							type="button"
							role="option"
							tabindex={-1}
							disabled={busy}
							class={classes.cell()}
							aria-label={emoji.label}
							aria-selected={selectedSet.has(emoji.char)}
							data-active={index === activeIndex || undefined}
							onclick={() => pick(emoji)}
							onpointermove={() => {
								if (index !== activeIndex) setActive(index, false);
							}}
						>
							{emoji.char}
						</button>
					{/each}
				</div>
			</section>
		{/each}

		{#if loading}
			<p class={classes.status()}>Loading emoji…</p>
		{:else if flat.length === 0}
			<p class={classes.status()}>No emoji found</p>
		{/if}
	</div>
</div>

<style>
	/* 1900 cells is too many to lay out at once, and too few to be worth a virtualizer. this
	   keeps every node in the DOM — so scrollIntoView and the flat keyboard index still work —
	   while the browser skips layout and paint for the sections nobody has scrolled to. */
	.emoji-section {
		content-visibility: auto;
	}
</style>
