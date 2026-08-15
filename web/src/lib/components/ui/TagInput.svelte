<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	// the box, its border and its state colours come from inputField, shared with the plain
	// rendering so flipping `rich` on an Input cannot change how the field looks
	export const tagInput = tv({
		slots: {
			root: "relative inline-flex w-full flex-col",
			// content-center is what centres a single row of tags on the min-h the size sets,
			// the way a plain input centres its text
			list: "flex min-w-0 flex-1 flex-wrap content-center items-center",
			item: "flex min-w-0",
			draftItem: "flex min-w-0 flex-1 items-center",
			chip: "max-w-full",
			// the leading icon pins to the first row rather than centring across all of them,
			// so it stays put as tags wrap
			icon: "text-foreground-subtle",
			// dimmed off the chip's own colour rather than a fixed token: a filter can sit on any
			// of Tag's six fills, and a muted grey goes muddy on the coloured ones in dark
			field: "shrink-0 opacity-70",
			label: "truncate",
			remove: "text-foreground-inherit -mr-0.5 flex min-h-0 shrink-0 rounded-xs p-0 transition-colors focus-visible:outline-1 focus-visible:outline-offset-1 focus-visible:outline-border-focus",
			draft: "w-full min-w-0 bg-transparent outline-none placeholder:text-foreground-placeholder placeholder:transition-opacity placeholder:duration-200 disabled:cursor-not-allowed motion-reduce:placeholder:transition-none",
			panel: "tag-panel fixed z-50 m-0 hidden max-h-[min(18rem,calc(100dvh-1rem))] w-72 max-w-[calc(100vw-1rem)] popover-transition flex-col overflow-hidden rounded-sm border border-border-default bg-background-default p-0 text-foreground-default open:flex",
			options: "min-h-0 flex-1 overflow-y-auto p-1",
			option: "flex w-full cursor-pointer items-center gap-2 rounded-sm bg-transparent px-2 py-1.5 text-left data-active:bg-background-subtle",
			optionLabel: "min-w-0 flex-1 truncate",
			empty: "px-2 py-6 text-center text-foreground-muted",
			footer: "mt-1.5 flex items-start gap-2",
			// hint and rejection share one grid cell so one can cross-fade over the other
			// without the footer changing height
			message: "grid min-w-0 flex-1",
			hint: "col-start-1 row-start-1 text-foreground-muted transition-opacity duration-200",
			rejection:
				"col-start-1 row-start-1 text-foreground-danger transition-opacity duration-200",
			counter: "shrink-0 text-foreground-subtle tabular-nums"
		},
		variants: {
			size: {
				small: {
					list: "gap-1",
					// basis, not min-width: a wrapping flex line only pushes an item to the next
					// row when its basis won't fit, and flex-1 then lets it fill that row
					draftItem: "basis-16",
					footer: "typography-paragraph-mini",
					panel: "typography-paragraph-small"
				},
				regular: {
					list: "gap-1.5",
					draftItem: "basis-20",
					footer: "typography-paragraph-small",
					panel: "typography-paragraph-regular"
				},
				large: {
					list: "gap-1.5",
					draftItem: "basis-24",
					footer: "typography-paragraph-small",
					panel: "typography-paragraph-regular"
				}
			},
			// once a chip is in the row it says what the field is for better than the placeholder
			// does, so the placeholder gets out of the way — fading, since the chip it makes room
			// for arrives on a spring rather than appearing
			hasTags: {
				true: { draft: "placeholder:opacity-0" },
				false: {}
			}
		},
		defaultVariants: {
			size: "regular",
			hasTags: false
		}
	});

	export type TagInputVariants = VariantProps<typeof tagInput>;

	// interior.dev's chip spring (stiffness 700, damping 46, mass 0.5) refitted to svelte/motion's
	// per-frame coefficients, the same way Tabs and Pagination carry theirs — 0.4% rms off the
	// original step response
	const CHIP = { stiffness: 0.146, damping: 0.64 };
	// how long the row takes to close over a chip that left — shared by the chips flipping into
	// place and by the draft sliding after them
	const REFLOW = 220;
	// exit is a plain ease-in upstream too, so it stays a transition rather than a spring
	const EXIT = 180;
	// the leaving chip drifts a little way into the gap it vacates, as a share of its own width.
	// Bounded, because a full width would slide it clean over its left-hand neighbour.
	const EXIT_DRIFT = { share: 0.3, min: 10, max: 28 };
	const REJECTION_LINGER = 2400;
</script>

<script lang="ts">
	import X from "$icon/x";
	import { tick, type Component, type Snippet } from "svelte";
	import { flip } from "svelte/animate";
	import { cubicIn, cubicOut } from "svelte/easing";
	import type { HTMLInputAttributes, SvelteHTMLElements } from "svelte/elements";
	import { Spring, prefersReducedMotion } from "svelte/motion";
	import {
		inputField,
		TAG_COMMIT_CHARS,
		type InputFieldVariants,
		type InputTag,
		type TagCommitKey,
		type TagRejection
	} from "$lib/components/ui/inputField";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Button from "$lib/components/ui/Button.svelte";

	interface Props extends Omit<HTMLInputAttributes, "class" | "value" | "size" | "list"> {
		/** two-way; the tokens the field holds, tags and filters alike */
		tags?: InputTag[];
		/** two-way; the uncommitted draft sitting after the last tag */
		value?: string;
		size?: InputFieldVariants["size"];
		error?: boolean;
		disabled?: boolean;
		loading?: boolean;
		iconLeft?: Component<SvelteHTMLElements["svg"]>;
		/** hard ceiling; shows a counter and turns further drafts away. Not `max`, which stays the
		 *  native numeric attribute the plain rendering forwards. */
		maxTags?: number;
		/** what commits the draft: hitting Enter, typing a space, typing a comma, or any mix of
		 *  the three. Whatever's in here splits a paste too. */
		commitOn?: TagCommitKey[];
		allowDuplicates?: boolean;
		/** vet a candidate before it lands; return a string to say why it didn't */
		validate?: (value: string) => boolean | string;
		/** typeahead source. Anything already added is dropped from the list. */
		suggestions?: InputTag[];
		/** take filtering over, e.g. to query a server: `suggestions` is then rendered as given */
		onSearch?: (query: string) => void;
		onAdd?: (tag: InputTag) => void;
		onRemove?: (tag: InputTag) => void;
		/** persistent helper text; a rejection cross-fades over it */
		hint?: string;
		emptyLabel?: string;
		/** names the field for screen readers */
		label?: string;
		/** the draft input, for callers that have to focus or measure it */
		element?: HTMLInputElement;
		class?: string;
		panelClass?: string;
		/** the body of a chip — this is where a User, a ColorBall, an avatar stack goes */
		tag?: Snippet<[InputTag]>;
		/** the body of a suggestion row; defaults to the chip's rendering */
		suggestion?: Snippet<[InputTag]>;
	}

	let {
		tags = $bindable([]),
		value = $bindable(""),
		size = "regular",
		error = false,
		disabled = false,
		loading = false,
		iconLeft,
		maxTags,
		commitOn = ["enter"],
		allowDuplicates = false,
		validate,
		suggestions = [],
		onSearch,
		onAdd,
		onRemove,
		hint,
		emptyLabel = "No matches",
		label,
		element = $bindable(),
		class: className,
		panelClass,
		tag: tagBody,
		suggestion: suggestionBody,
		...rest
	}: Props = $props();

	const panelId = $props.id();
	const hintId = `${panelId}-hint`;
	const optionsId = `${panelId}-options`;
	const optionId = (index: number) => `${panelId}-option-${index}`;
	// anchor-name has to be a unique custom ident per instance, so it cannot live in the
	// stylesheet; naming it explicitly is also what keeps the panel off the viewport corner
	const anchorName = `--tag-input-${panelId.replace(/[^a-zA-Z0-9_-]/g, "-")}`;

	/** index of the chip Backspace has highlighted but not yet removed, -1 for none */
	let armed = $state(-1);
	let rejection = $state<TagRejection>();
	let rejectionDetail = $state<string>();
	let rejectionTimer: ReturnType<typeof setTimeout>;
	let announcement = $state("");
	let draftFocused = $state(false);
	/** Escape hides the panel without blurring, so it needs its own flag — reusing the focus
	 *  one would keep the panel shut for the rest of the visit */
	let dismissed = $state(false);
	let activeIndex = $state(-1);

	let panelEl = $state<HTMLElement>();
	let optionsEl = $state<HTMLElement>();

	// one spring covers both chip moments: a new chip springs up from 0.9, and a chip a duplicate
	// landed on springs back down from 1.12. Only the chip at `popIndex` reads it, so there is no
	// need for one spring per tag.
	const pop = new Spring({ scale: 1, opacity: 1 }, CHIP);
	let popIndex = $state(-1);

	const atLimit = $derived(maxTags !== undefined && tags.length >= maxTags);
	// what makes two tags the same tag: the pair, not the two halves glued together. A value
	// is free to contain spaces, so joining on one would let `author` + `a b` collide with
	// `author a` + `b`.
	const identity = (tag: InputTag) => JSON.stringify([tag.field ?? "", tag.value]);
	const chosen = $derived(new Set(tags.map(identity)));

	const query = $derived(value.trim().toLowerCase());
	const visible = $derived(
		(onSearch || query === ""
			? suggestions
			: suggestions.filter(
					(option) =>
						(option.label ?? option.value).toLowerCase().includes(query) ||
						option.value.toLowerCase().includes(query)
				)
		).filter((option) => allowDuplicates || !chosen.has(identity(option)))
	);

	// a duplicate value is legal when allowDuplicates is on, so the key carries which occurrence
	// this is — otherwise the second copy collides with the first and the each block throws
	const rows = $derived.by(() => {
		// a null-prototype bag, not a Map: this is a throwaway counter inside the derived, and a
		// plain object can't be mistaken for the reactive state SvelteMap exists for
		const seen: Record<string, number> = Object.create(null);
		return tags.map((tag, index) => {
			const key = identity(tag);
			const seq = seen[key] ?? 0;
			seen[key] = seq + 1;
			return { tag, index, key: seq === 0 ? key : `${key}#${seq}` };
		});
	});

	const box = $derived(inputField({ size, error, disabled, rich: true, class: className }));
	const slots = $derived(tagInput({ size, hasTags: tags.length > 0 }));
	const iconSize = $derived(size === "large" ? "size-5" : "size-4");
	const glyphSize = $derived(size === "large" ? "size-3.5" : "size-3");

	// Enter is a key, so the keydown handler takes it; space and comma arrive as text, so they're
	// caught as the draft changes. Both readings come off the same list.
	const commitsOnEnter = $derived(commitOn.includes("enter"));
	const separators = $derived(commitOn.map((key) => TAG_COMMIT_CHARS[key]));
	// newline, space and comma all stand for themselves inside a character class, so there is
	// nothing to escape — and an empty list gives `[]`, which matches nothing, as it should
	const splitter = $derived(new RegExp(`[${separators.join("")}]`));

	const clean = (raw: string) => raw.trim().replace(/\s+/g, " ");
	const labelOf = (tag: InputTag) => tag.label ?? tag.value;

	const reject = (reason: TagRejection, detail?: string) => {
		rejection = reason;
		rejectionDetail = detail;
		clearTimeout(rejectionTimer);
		rejectionTimer = setTimeout(() => {
			rejection = undefined;
			rejectionDetail = undefined;
		}, REJECTION_LINGER);
	};

	const springTo = (index: number, from: { scale: number; opacity: number }) => {
		popIndex = index;
		if (prefersReducedMotion.current) return;
		pop.set(from, { instant: true });
		pop.target = { scale: 1, opacity: 1 };
	};

	/** Commit a candidate. Returns whether it landed, so the caller knows to clear the draft. */
	const add = (candidate: InputTag) => {
		if (disabled) return false;

		const tag = { ...candidate, value: clean(candidate.value) };
		if (tag.value === "") return false;

		if (atLimit) {
			reject("limit");
			return false;
		}

		const clash = tags.findIndex((existing) => identity(existing) === identity(tag));
		if (clash !== -1 && !allowDuplicates) {
			reject("duplicate");
			springTo(clash, { scale: 1.12, opacity: 1 });
			return false;
		}

		// validate answers false to reject silently, or a string to reject with a reason
		const verdict = validate?.(tag.value);
		if (verdict === false) {
			reject("invalid");
			return false;
		}
		if (verdict !== true && verdict !== undefined) {
			reject("invalid", verdict);
			return false;
		}

		sweepDraft(() => (tags = [...tags, tag]));
		onAdd?.(tag);
		announcement = `Added ${labelOf(tag)}`;
		springTo(tags.length - 1, { scale: 0.9, opacity: 0 });
		return true;
	};

	const removeAt = (index: number) => {
		const tag = tags[index];
		if (disabled || !tag) return;
		sweepDraft(() => (tags = tags.toSpliced(index, 1)));
		onRemove?.(tag);
		announcement = `Removed ${labelOf(tag)}`;
		armed = -1;
		popIndex = -1;
		element?.focus();
	};

	const pick = (option: InputTag) => {
		if (add(option)) {
			value = "";
			if (element) element.value = "";
			onSearch?.("");
			activeIndex = 0;
		}
		element?.focus();
	};

	/** Commit everything before the last separator, and hand back what should stay in the draft. */
	const commitSplit = (raw: string, keepTail: boolean) => {
		const parts = raw.split(splitter);
		const tail = keepTail ? (parts.pop() ?? "") : "";
		for (const part of parts) add({ value: part });
		return tail;
	};

	const setDraft = (next: string) => {
		value = next;
		// the element has to be written directly too: typing "a," leaves `value` at "a", so the
		// attribute never changes and the comma would sit there in the DOM
		if (element) element.value = next;
	};

	const onInput = (event: Event) => {
		// SAFETY: this handler is bound to the field's own input element.
		const raw = (event.currentTarget as HTMLInputElement).value;
		armed = -1;
		dismissed = false;
		setDraft(separators.some((s) => raw.includes(s)) ? commitSplit(raw, true) : raw);
		onSearch?.(value.trim());
		activeIndex = visible.length > 0 ? 0 : -1;
	};

	const onPaste = (event: ClipboardEvent) => {
		const text = event.clipboardData?.getData("text");
		if (!text || !separators.some((s) => text.includes(s))) return;
		event.preventDefault();
		commitSplit(text, false);
		setDraft("");
		onSearch?.("");
	};

	const move = (delta: number) => {
		if (visible.length === 0) return;
		const next = (activeIndex + delta + visible.length) % visible.length;
		activeIndex = next;
		optionsEl
			?.querySelector(`#${CSS.escape(optionId(next))}`)
			?.scrollIntoView({ block: "nearest" });
	};

	const onKeydown = (event: KeyboardEvent) => {
		// SAFETY: this handler is bound to the field's own input element.
		const el = event.currentTarget as HTMLInputElement;
		const atStart = el.selectionStart === 0 && el.selectionEnd === 0;

		switch (event.key) {
			case "ArrowDown":
				if (!open) break;
				event.preventDefault();
				move(1);
				break;
			case "ArrowUp":
				if (!open) break;
				event.preventDefault();
				move(-1);
				break;
			case "Enter": {
				const option = open ? visible[activeIndex] : undefined;
				// taking the highlighted suggestion is what the panel is there for, no matter what
				// commits a typed draft
				if (option) {
					event.preventDefault();
					pick(option);
				} else if (commitsOnEnter) {
					// a bare Enter in a form would submit it, whether or not the draft lands
					event.preventDefault();
					if (add({ value })) setDraft("");
				}
				// otherwise Enter isn't ours: let the form have it
				break;
			}
			case "Backspace":
				if (value !== "" || tags.length === 0) break;
				event.preventDefault();
				// first press highlights the last chip, second one takes it
				if (armed === -1) armed = tags.length - 1;
				else removeAt(armed);
				break;
			case "Delete":
				if (armed === -1) break;
				event.preventDefault();
				removeAt(armed);
				break;
			case "ArrowLeft":
				if (!atStart || tags.length === 0) break;
				event.preventDefault();
				armed = armed === -1 ? tags.length - 1 : Math.max(0, armed - 1);
				break;
			case "ArrowRight":
				if (armed === -1) break;
				event.preventDefault();
				armed = armed === tags.length - 1 ? -1 : armed + 1;
				break;
			case "Escape":
				if (open) {
					event.preventDefault();
					dismissed = true;
				} else if (armed !== -1) {
					event.preventDefault();
					armed = -1;
				}
				break;
		}
	};

	// clicking the field's padding or the gaps between chips should land in the draft, the way
	// clicking anywhere in a plain input does. pointerdown, so it beats the browser's own focus.
	const onPointerDown = (event: PointerEvent) => {
		// SAFETY: the listener sits on the field wrapper, so the target is an element inside it.
		if (disabled || (event.target as HTMLElement).closest("button")) return;
		if (event.target === element) return;
		event.preventDefault();
		element?.focus();
	};

	let open = $state(false);
	const wantsPanel = $derived(draftFocused && !dismissed && !disabled && suggestions.length > 0);

	$effect(() => {
		const el = panelEl;
		if (!el) return;
		const shown = el.matches(":popover-open");
		if (wantsPanel && !shown) el.showPopover();
		else if (!wantsPanel && shown) el.hidePopover();
	});

	// fade and shrink, plus a short drift the way the row is closing. This is svelte's own `scale`
	// shape, hand-rolled only because it has to carry the drift too.
	const chipExit = (node: Element) => {
		// SAFETY: svelte hands a transition the element it is leaving, a chip <li> here.
		const el = node as HTMLElement;
		// svelte pulls a leaving chip out of the flex flow and pins it back in place with an inline
		// transform, since as the sole absolute child the browser would otherwise park it at the
		// row's left edge. Keep that in front of ours, the way the built-in transitions do, or every
		// chip but the first teleports before it fades.
		const held = getComputedStyle(el).transform;
		const drift = Math.min(
			EXIT_DRIFT.max,
			Math.max(EXIT_DRIFT.min, el.offsetWidth * EXIT_DRIFT.share)
		);
		return {
			duration: prefersReducedMotion.current ? 0 : EXIT,
			easing: cubicIn,
			css: (t: number, u: number) =>
				`transform: ${held === "none" ? "" : held} translateX(${-u * drift}px) scale(${0.9 + 0.1 * t}); opacity: ${t}`
		};
	};

	let draftItemEl = $state<HTMLLIElement>();

	/** The chips after a removed one slide into the gap, and that sweep is what makes a removal
	 *  read as a removal. The draft sits outside the each block, so it can't take an `animate:`
	 *  directive and was snapping across instead — which is what made the LAST chip look like a
	 *  bare fade: with nothing behind it, the draft is the only thing left to move. So FLIP it by
	 *  hand around whatever changes the row, on the same curve the chips get. */
	const sweepDraft = (change: () => void) => {
		const el = draftItemEl;
		const from = el?.getBoundingClientRect().left;
		change();
		if (!el || from === undefined || prefersReducedMotion.current) return;
		tick().then(() => {
			const dx = from - el.getBoundingClientRect().left;
			if (dx === 0) return;
			// sampled rather than handed a cubic-bezier, so it is the exact same curve `reflow`
			// gives the chips — close-but-not-equal shows up as the draft lagging behind them
			el.animate(
				Array.from({ length: 21 }, (_, i) => ({
					transform: `translateX(${dx * (1 - cubicOut(i / 20))}px)`
				})),
				{ duration: REFLOW }
			);
		});
	};

	const reflow = $derived({
		duration: prefersReducedMotion.current ? 0 : REFLOW,
		easing: cubicOut
	});

	const rejectionText = $derived.by(() => {
		switch (rejection) {
			case "duplicate":
				return "Already added";
			case "limit":
				return `Limit of ${maxTags} reached`;
			case "invalid":
				return rejectionDetail ?? "Not allowed";
			default:
				return "";
		}
	});
</script>

<div class={slots.root()}>
	<!-- the box is chrome around the real controls, and the pointerdown is a mouse-only
	     convenience — a keyboard reaches the draft by tabbing to it, so there is no key handler
	     to pair with. role=presentation says that rather than inventing a widget role. -->
	<div
		class={box}
		role="presentation"
		onpointerdown={onPointerDown}
		style="anchor-name: {anchorName}"
	>
		{#if iconLeft}
			{@const IconLeft = iconLeft}
			<IconLeft class={slots.icon({ class: iconSize })} aria-hidden="true" />
		{/if}

		<ul class={slots.list()}>
			{#each rows as { tag, index, key } (key)}
				<li class={slots.item()} animate:flip={reflow} out:chipExit>
					<Tag
						{size}
						color={armed === index ? "gray" : tag.color}
						icon={tag.icon}
						class={slots.chip({
							class: armed === index ? "border border-border-focus" : undefined
						})}
						style={index === popIndex
							? `transform: scale(${pop.current.scale}); opacity: ${pop.current.opacity}`
							: undefined}
					>
						{#if tagBody}
							{@render tagBody(tag)}
						{:else}
							{#if tag.field}
								<span class={slots.field()}>{tag.field}:</span>
							{/if}
							<span class={slots.label()}>{labelOf(tag)}</span>
						{/if}
						{#if !disabled}
							<!-- <button
								type="button"
								class={slots.remove()}
								aria-label="Remove {labelOf(tag)}"
								onclick={() => removeAt(index)}
							>
								<X class={glyphSize} aria-hidden="true" />
							</button> -->
							<Button
								class={slots.remove()}
								aria-label="Remove {labelOf(tag)}"
								onclick={() => removeAt(index)}
								variant="ghost"
								size="mini"
							>
								<X class={glyphSize} aria-hidden="true" />
							</Button>
						{/if}
					</Tag>
				</li>
			{/each}

			<li bind:this={draftItemEl} class={slots.draftItem()}>
				<input
					bind:this={element}
					{disabled}
					{value}
					class={slots.draft()}
					oninput={onInput}
					onkeydown={onKeydown}
					onpaste={onPaste}
					onfocus={() => {
						draftFocused = true;
						dismissed = false;
					}}
					onblur={() => {
						draftFocused = false;
						armed = -1;
					}}
					aria-label={label}
					aria-invalid={error}
					aria-busy={loading}
					aria-describedby={hint ? hintId : undefined}
					role={suggestions.length > 0 ? "combobox" : undefined}
					aria-expanded={suggestions.length > 0 ? open : undefined}
					aria-controls={suggestions.length > 0 ? optionsId : undefined}
					aria-activedescendant={open && activeIndex >= 0
						? optionId(activeIndex)
						: undefined}
					autocomplete="off"
					{...rest}
				/>
			</li>
		</ul>

		{#if loading}
			<Spinner class="{iconSize} mt-0.5 shrink-0 self-start" />
		{/if}
	</div>

	<!-- no suggestions means no typeahead, so the popover isn't built at all rather than sitting
	     in the top layer empty -->
	{#if suggestions.length > 0}
		<div
			bind:this={panelEl}
			id={panelId}
			popover="manual"
			ontoggle={(event) => (open = (event as ToggleEvent).newState === "open")}
			style="position-anchor: {anchorName}"
			class={slots.panel({ class: panelClass })}
		>
			<div
				bind:this={optionsEl}
				id={optionsId}
				role="listbox"
				aria-label={label}
				class={slots.options()}
			>
				{#each visible as option, index (identity(option))}
					<button
						id={optionId(index)}
						type="button"
						role="option"
						tabindex={-1}
						class={slots.option()}
						data-active={index === activeIndex || undefined}
						aria-selected={index === activeIndex}
						onpointerdown={(event) => event.preventDefault()}
						onclick={() => pick(option)}
						onpointermove={() => (activeIndex = index)}
					>
						{#if suggestionBody}
							{@render suggestionBody(option)}
						{:else if tagBody}
							{@render tagBody(option)}
						{:else}
							{#if option.icon}
								{@const OptionIcon = option.icon}
								<OptionIcon
									class="size-4 shrink-0 text-foreground-subtle"
									aria-hidden="true"
								/>
							{/if}
							{#if option.field}
								<span class={slots.field()}>{option.field}:</span>
							{/if}
							<span class={slots.optionLabel()}>{labelOf(option)}</span>
						{/if}
					</button>
				{:else}
					<p class={slots.empty()}>{emptyLabel}</p>
				{/each}
			</div>
		</div>
	{/if}

	{#if hint || maxTags !== undefined || rejection}
		<div class={slots.footer()}>
			<div class={slots.message()}>
				<span id={hintId} class={slots.hint()} style:opacity={rejection ? 0 : 1}
					>{hint ?? ""}</span
				>
				<span
					class={slots.rejection()}
					style:opacity={rejection ? 1 : 0}
					aria-hidden={!rejection}
				>
					{rejectionText}
				</span>
			</div>
			{#if maxTags !== undefined}
				<span class={slots.counter()}>{tags.length}/{maxTags}</span>
			{/if}
		</div>
	{/if}

	<span class="sr-only" role="status" aria-live="polite">{announcement}</span>
</div>

<style>
	/* anchor positioning went Baseline in early 2026; without it the popover falls back to the
	   UA's centred position, the same trade-off Dropdown and Combobox already take. */
	@supports (position-area: bottom) and (position-try: flip-block) {
		.tag-panel {
			/* the gap to the field — margin, because position-area owns inset */
			margin-top: 0.25rem;
			position-area: block-end span-inline-end;
			position-try: flip-block;
		}
	}
</style>
