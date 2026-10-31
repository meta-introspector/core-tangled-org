<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const tagInput = tv({
		slots: {
			root: "relative inline-flex w-full flex-col",
			list: "flex min-w-0 flex-1 flex-wrap content-center items-center",
			item: "flex min-w-0",
			draftItem: "flex min-w-0 flex-1 items-center",
			chip: "max-w-full rounded-sm py-0 ring-1 inset-ring-0 ring-border-default",
			icon: "shrink-0 text-foreground-subtle",
			spinner: "shrink-0 self-start",
			field: "shrink-0 opacity-70",
			label: "truncate",
			remove: "text-foreground-inherit flex min-h-0 min-w-0 shrink-0 rounded-sm p-none shadow-none hover:bg-alpha-dark-10 focus-visible:outline-1 focus-visible:outline-offset-1 focus-visible:outline-border-focus",
			draft: "w-full min-w-0 bg-transparent px-1 outline-none placeholder:text-foreground-placeholder placeholder:transition-opacity placeholder:duration-200 disabled:cursor-not-allowed motion-reduce:placeholder:transition-none pointer-coarse:text-[1rem]",
			panel: "tag-panel fixed inset-auto z-50 m-none hidden h-fit max-h-[min(18rem,calc(100dvh-1rem))] w-72 max-w-[calc(100vw-1rem)] popover-transition flex-col overflow-hidden rounded-md bg-background-default p-none text-foreground-default edge-ring open:flex",
			options:
				"min-h-0 flex-auto touch-pan-y overflow-y-auto overscroll-contain p-2xs [-webkit-overflow-scrolling:touch]",
			option: "flex w-full cursor-pointer items-center gap-xs rounded-sm bg-transparent px-xs py-1.5 text-left data-active:bg-background-subtle",
			optionLabel: "min-w-0 flex-1 truncate",
			empty: "px-xs py-xl text-center text-foreground-muted",
			footer: "mt-1.5 flex items-start gap-xs",
			message: "grid min-w-0 flex-1",
			hint: "col-start-1 row-start-1 text-foreground-muted transition-opacity duration-200",
			rejection:
				"col-start-1 row-start-1 text-foreground-danger transition-opacity duration-200",
			counter: "shrink-0 text-foreground-subtle tabular-nums"
		},
		variants: {
			size: {
				mini: {
					icon: "ml-0.5",
					spinner: "m-0.5",
					chip: "h-4 gap-1 pr-px pl-1 text-[0.625rem]/[1.2]",
					remove: "size-3",
					list: "gap-2xs",
					draftItem: "basis-16",
					footer: "typography-paragraph-mini",
					panel: "typography-paragraph-mini"
				},
				small: {
					icon: "ml-0.75",
					spinner: "m-0.75",
					chip: "h-5 gap-1.5 pr-0.5 pl-1.5 typography-paragraph-mini leading-4",
					remove: "size-3.5",
					list: "gap-2xs",
					// basis, not min-width: a wrapping flex line only pushes an item to the next
					// row when its basis won't fit, and flex-1 then lets it fill that row
					draftItem: "basis-16",
					footer: "typography-paragraph-mini",
					panel: "typography-paragraph-small"
				},
				regular: {
					icon: "ml-1.25",
					spinner: "m-1.25",
					chip: "h-6 gap-2.5 pr-0.75 pl-2 typography-paragraph-small leading-4",
					remove: "size-3.5",
					list: "gap-1.5",
					draftItem: "basis-20",
					footer: "typography-paragraph-small",
					panel: "typography-paragraph-regular"
				},
				large: {
					icon: "ml-1.5",
					spinner: "m-1.5",
					chip: "h-7 gap-2.5 pr-1 pl-2.5 typography-paragraph-regular leading-5",
					remove: "size-4",
					list: "gap-1.5",
					draftItem: "basis-24",
					footer: "typography-paragraph-small",
					panel: "typography-paragraph-regular"
				}
			},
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

	const CHIP = { stiffness: 0.146, damping: 0.64 };
	const REFLOW = 220;
	const EXIT = 180;
	const EXIT_DRIFT = { share: 0.3, min: 10, max: 28 };
	const REJECTION_LINGER = 2400;
</script>

<script lang="ts">
	import X from "$icon/x";
	import { tick, untrack, type Component, type Snippet } from "svelte";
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
	} from "#lib/components/ui/inputField.ts";
	import { popoverOrigin, type PopoverOrigin } from "#lib/components/ui/popover.svelte.ts";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";

	interface Props extends Omit<HTMLInputAttributes, "class" | "value" | "size" | "list"> {
		tags?: InputTag[];
		value?: string;
		size?: InputFieldVariants["size"];
		error?: boolean;
		disabled?: boolean;
		loading?: boolean;
		iconLeft?: Component<SvelteHTMLElements["svg"]>;
		maxTags?: number;
		commitOn?: TagCommitKey[];
		allowDuplicates?: boolean;
		validate?: (value: string) => boolean | string;
		suggestions?: InputTag[];
		onSearch?: (query: string) => void;
		onAdd?: (tag: InputTag) => void;
		onRemove?: (tag: InputTag) => void;
		hint?: string;
		emptyLabel?: string;
		label?: string;
		element?: HTMLInputElement;
		class?: string;
		panelClass?: string;
		origin?: PopoverOrigin;
		tag?: Snippet<[InputTag]>;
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
		origin,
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

	let armed = $state(-1);
	let rejection = $state<TagRejection>();
	let rejectionDetail = $state<string>();
	let rejectionTimer: ReturnType<typeof setTimeout>;
	let announcement = $state("");
	let draftFocused = $state(false);
	let dismissed = $state(false);
	let activeIndex = $state(-1);

	let fieldEl = $state<HTMLElement>();
	let panelEl = $state<HTMLElement>();
	let optionsEl = $state<HTMLElement>();

	const pop = new Spring({ scale: 1, opacity: 1 }, CHIP);
	let popIndex = $state(-1);

	const atLimit = $derived(maxTags !== undefined && tags.length >= maxTags);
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

	const rows = $derived.by(() => {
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
	const iconSize = $derived(
		size === "large" ? "size-4" : size === "mini" ? "size-3" : "size-3.5"
	);
	const glyphSize = buttonIcon({ size: "mini" });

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

	const add = (candidate: InputTag | string) => {
		if (disabled) return false;

		const draft = typeof candidate === "string" ? { value: candidate } : candidate;
		const tag = { ...draft, value: clean(draft.value) };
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

		const verdict = validate?.(tag.value);
		if (verdict === false || typeof verdict === "string") {
			reject("invalid", typeof verdict === "string" ? verdict : undefined);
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

	const commitSplit = (raw: string, keepTail: boolean) => {
		const parts = raw.split(splitter);
		const tail = keepTail ? (parts.pop() ?? "") : "";
		for (const part of parts) add(part);
		return tail;
	};

	const setDraft = (next: string) => {
		value = next;
		if (element) element.value = next;
	};

	const onInput = (event: Event) => {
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
				if (option) {
					event.preventDefault();
					pick(option);
				} else if (commitsOnEnter) {
					event.preventDefault();
					if (add(value)) setDraft("");
				}
				// otherwise Enter isn't ours: let the form have it
				break;
			}
			case "Backspace":
				if (value !== "" || tags.length === 0) break;
				event.preventDefault();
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

	// pointerdown, so it beats the browser's own focus.
	const onPointerDown = (event: PointerEvent) => {
		if (disabled || (event.target as HTMLElement).closest("button")) return;
		if (event.target === element) return;
		event.preventDefault();
		element?.focus();
	};

	let open = $state(false);
	const wantsPanel = $derived(draftFocused && !dismissed && !disabled && suggestions.length > 0);

	$effect(() => {
		const count = visible.length;
		untrack(() => {
			activeIndex = count === 0 ? -1 : Math.min(Math.max(activeIndex, 0), count - 1);
		});
	});

	$effect(() => {
		const el = panelEl;
		if (!el) return;
		const shown = el.matches(":popover-open");
		if (wantsPanel && !shown) el.showPopover();
		else if (!wantsPanel && shown) el.hidePopover();
	});

	const chipExit = (node: Element) => {
		const el = node as HTMLElement;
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
	<div
		class={box}
		bind:this={fieldEl}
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
						data-testid="tag"
						data-value={tag.value}
						{size}
						color={armed === index ? "inset" : tag.color}
						icon={tag.icon}
						class={slots.chip({
							class:
								armed === index
									? "ring-border-focus"
									: (tag.color ?? "default") === "default"
										? "bg-background-subtle"
										: undefined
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
			<Spinner class={slots.spinner({ class: iconSize })} />
		{/if}
	</div>

	{#if suggestions.length > 0}
		<div
			bind:this={panelEl}
			id={panelId}
			popover="manual"
			ontoggle={(event) => (open = (event as ToggleEvent).newState === "open")}
			style="position-anchor: {anchorName}"
			class={slots.panel({ class: panelClass })}
			{@attach popoverOrigin(
				() => fieldEl,
				() => origin
			)}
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
									class="size-3.5 shrink-0 text-foreground-subtle"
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
			position: absolute;
			/* the gap to the field — margin, because position-area owns inset */
			margin-top: 0.25rem;
			position-area: block-end span-inline-end;
			position-try: flip-block;
		}
	}
</style>
