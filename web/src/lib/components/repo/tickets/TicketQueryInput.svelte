<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const ticketQueryInput = tv({
		slots: {
			root: "relative w-full min-w-0",
			text: "relative min-w-0 flex-1 self-stretch overflow-hidden pointer-coarse:text-[1rem]",
			mirror: "pointer-events-none absolute inset-0 flex items-center whitespace-pre",
			input: [
				"relative size-full min-w-0 bg-transparent text-transparent caret-foreground-default outline-none",
				"selection:bg-background-info-subtle placeholder:text-foreground-placeholder"
			],
			panel: [
				"fixed inset-auto m-none hidden h-fit max-h-72 flex-col gap-3xs overflow-y-auto open:flex",
				"rounded-md bg-background-default p-2xs typography-paragraph-small shadow-regular edge-ring dark:shadow-none"
			],
			option: [
				"flex w-full cursor-pointer items-center gap-xs rounded-sm px-xs py-1.5 text-left",
				"data-active:bg-background-subtle"
			],
			message: "mt-3xs typography-paragraph-small text-foreground-danger"
		}
	});

	export type SegmentKind =
		"space" | "text" | "phrase" | "negation" | "key" | "value" | "comma" | "invalid";

	export interface Segment {
		kind: SegmentKind;
		text: string;
		problem?: string;
	}

	const SEGMENT_CLASS: Record<SegmentKind, string> = {
		space: "",
		text: "text-foreground-default",
		phrase: "text-foreground-default",
		negation: "text-foreground-danger",
		key: "text-foreground-info",
		value: "text-foreground-default",
		comma: "text-foreground-muted",
		invalid:
			"text-foreground-default underline decoration-foreground-danger decoration-wavy underline-offset-2"
	};
</script>

<script lang="ts">
	import { tick } from "svelte";
	import MagnifyingGlass from "$icon/magnifying-glass";
	import Cross from "$icon/cross";
	import User from "#lib/components/ui/User.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import { inputField } from "#lib/components/ui/inputField.ts";
	import {
		accept as applySuggestion,
		suggest,
		tokenize,
		TICKET_DIALECT,
		type QueryDialect,
		type Suggestion,
		type Viewer
	} from "#lib/ticketQuery.ts";

	interface Props {
		value?: string;
		name?: string;
		/** the accessible name and the placeholder text */
		label: string;
		placeholder?: string;
		/** the label names to suggest */
		labels?: readonly string[];
		isPull?: boolean;
		viewer?: Viewer;
		/** the error for the submitted query */
		error?: string | null;
		/** the text that clear sets */
		resetTo?: string;
		dialect?: QueryDialect;
		onclear?: () => void;
	}

	let {
		value = $bindable(""),
		name = "q",
		label,
		placeholder,
		labels = [],
		isPull = false,
		viewer,
		error = null,
		resetTo = "",
		dialect = TICKET_DIALECT,
		onclear
	}: Props = $props();

	const id = $props.id();
	const listId = `${id}-suggestions`;
	const messageId = `${id}-message`;
	const classes = ticketQueryInput();

	let input = $state<HTMLInputElement>();
	let fieldEl = $state<HTMLElement>();
	let panelEl = $state<HTMLElement>();
	let place = $state({ left: 0, top: 0, width: 0 });
	let caret = $state(0);
	let scroll = $state(0);
	let focused = $state(false);
	let dismissed = $state(false);
	let activeIndex = $state(-1);

	/** the colored segments that cover all of the value */
	const segments = $derived.by((): Segment[] => {
		const out: Segment[] = [];
		const push = (kind: SegmentKind, from: number, to: number, problem?: string) => {
			if (to > from) out.push({ kind, text: value.slice(from, to), problem });
		};
		let at = 0;
		for (const token of tokenize(value, dialect.qualifiers)) {
			push("space", at, token.start);
			const body = token.negated ? token.start + 1 : token.start;
			if (token.negated) push("negation", token.start, body);
			if (token.kind === "word" || (token.kind === "qualifier" && !token.known)) {
				push("text", body, token.end);
			} else if (token.kind === "phrase") {
				push("phrase", body, token.end);
			} else {
				const missing = token.values.find((v) => v.text.trim() === "");
				const keyProblem = missing ? dialect.problem(token.key, "") : null;
				push(keyProblem ? "invalid" : "key", body, token.keyEnd, keyProblem ?? undefined);
				let cursor = token.keyEnd;
				for (const v of token.values) {
					push("comma", cursor, v.start);
					const problem =
						v.text.trim() === "" ? null : dialect.problem(token.key, v.text);
					push(problem ? "invalid" : "value", v.start, v.end, problem ?? undefined);
					cursor = v.end;
				}
				push("comma", cursor, token.end);
			}
			at = token.end;
		}
		push("space", at, value.length);
		return out;
	});

	const problems = $derived(segments.flatMap((s) => (s.problem ? [s.problem] : [])));

	const suggestions = $derived(
		focused && !dismissed ? suggest(value, caret, { labels, isPull, viewer }, dialect) : null
	);
	const open = $derived(suggestions !== null && suggestions.items.length > 0);

	$effect(() => {
		void suggestions?.from;
		activeIndex = suggestions?.items.findIndex((item) => item.preselect) ?? -1;
	});

	const sync = () => {
		if (!input) return;
		caret = input.selectionStart ?? value.length;
		scroll = input.scrollLeft;
	};

	const choose = async (item: Suggestion) => {
		if (!suggestions) return;
		const next = applySuggestion(value, suggestions, item);
		value = next.query;
		await tick();
		input?.focus();
		input?.setSelectionRange(next.caret, next.caret);
		sync();
	};

	const onkeydown = (event: KeyboardEvent) => {
		if (event.isComposing) return;
		const items = open && suggestions ? suggestions.items : [];
		switch (event.key) {
			case "ArrowDown":
				if (!items.length) return;
				activeIndex = (activeIndex + 1) % items.length;
				break;
			case "ArrowUp":
				if (!items.length) return;
				activeIndex = activeIndex <= 0 ? items.length - 1 : activeIndex - 1;
				break;
			case "Tab":
				if (!items.length || event.shiftKey) return;
				if (activeIndex < 0 && suggestions?.from === suggestions?.to) return;
				void choose(items[Math.max(activeIndex, 0)]);
				break;
			case "Enter":
				if (activeIndex < 0 || !items[activeIndex]) return;
				void choose(items[activeIndex]);
				break;
			case "Escape":
				if (!items.length) return;
				dismissed = true;
				break;
			default:
				return;
		}
		event.preventDefault();
	};

	/** adds a space at the end of the text */
	const spaced = (text: string) => (text && !/\s$/.test(text) ? `${text} ` : text);

	const toEnd = async () => {
		await tick();
		if (!input) return;
		const end = input.value.length;
		input.setSelectionRange(end, end);
		input.scrollLeft = input.scrollWidth;
		sync();
	};

	let pointerFocus = false;

	const onfocus = () => {
		focused = true;
		dismissed = false;
		value = spaced(value);
		if (!pointerFocus) void toEnd();
	};

	const onclick = () => {
		if (!pointerFocus) return sync();
		pointerFocus = false;
		void toEnd();
	};

	const clear = () => {
		value = spaced(resetTo);
		input?.focus();
		dismissed = true;
		void toEnd();
		onclear?.();
	};

	const PANEL_GAP = 4;

	const measure = () => {
		if (!fieldEl) return;
		const rect = fieldEl.getBoundingClientRect();
		place = { left: rect.left, top: rect.bottom + PANEL_GAP, width: rect.width };
	};

	$effect(() => {
		const panel = panelEl;
		if (!panel) return;
		const shown = panel.matches(":popover-open");
		if (open && !shown) {
			measure();
			panel.showPopover();
		} else if (!open && shown) panel.hidePopover();
	});

	$effect(() => {
		if (!open) return;
		window.addEventListener("scroll", measure, true);
		window.addEventListener("resize", measure);
		return () => {
			window.removeEventListener("scroll", measure, true);
			window.removeEventListener("resize", measure);
		};
	});

	const describedBy = $derived(error ? messageId : undefined);
</script>

<div class={classes.root()}>
	<div
		bind:this={fieldEl}
		class={inputField({ size: "regular", error: !!error, class: "relative pr-8" })}
	>
		<MagnifyingGlass class="size-3.5 shrink-0 text-foreground-subtle" aria-hidden="true" />
		<div class={classes.text()}>
			<div class={classes.mirror()} aria-hidden="true" data-query-mirror>
				<span class="block" style:transform="translateX({-scroll}px)"
					>{#each segments as segment, index (index)}<span
							class={SEGMENT_CLASS[segment.kind]}
							data-segment={segment.kind}
							title={segment.problem}>{segment.text}</span
						>{/each}</span
				>
			</div>
			<input
				bind:this={input}
				bind:value
				{name}
				type="text"
				role="combobox"
				autocomplete="off"
				autocapitalize="off"
				spellcheck="false"
				enterkeyhint="search"
				aria-label={label}
				aria-autocomplete="list"
				aria-expanded={open}
				aria-controls={listId}
				aria-activedescendant={open && activeIndex >= 0
					? `${listId}-${activeIndex}`
					: undefined}
				aria-invalid={error ? true : undefined}
				aria-describedby={describedBy}
				data-testid="q"
				data-problems={problems.length || undefined}
				placeholder={placeholder ?? `${label}…`}
				class={classes.input()}
				oninput={() => {
					dismissed = false;
					sync();
				}}
				{onkeydown}
				onkeyup={sync}
				onpointerdown={() => {
					if (!focused) pointerFocus = true;
				}}
				{onclick}
				onselect={sync}
				onscroll={sync}
				{onfocus}
				onblur={() => (focused = false)}
			/>
		</div>
		{#if value}
			<Button
				type="button"
				variant="ghost"
				size="small"
				icon={Cross}
				onclick={clear}
				aria-label="Clear search"
				class="absolute top-1/2 right-1 -translate-y-1/2"
			/>
		{/if}
	</div>

	<div
		bind:this={panelEl}
		popover="manual"
		id={listId}
		role="listbox"
		aria-label="Search suggestions"
		style:left="{place.left}px"
		style:top="{place.top}px"
		style:width="{place.width}px"
		class={classes.panel()}
	>
		{#if open && suggestions}
			{#each suggestions.items as item, index (item.label)}
				<button
					id={`${listId}-${index}`}
					type="button"
					role="option"
					tabindex={-1}
					aria-selected={index === activeIndex}
					data-active={index === activeIndex || undefined}
					class={classes.option()}
					onpointerdown={(event) => event.preventDefault()}
					onpointermove={() => (activeIndex = index)}
					onclick={() => choose(item)}
				>
					{#if item.avatar}
						<User did={item.avatar} handle={item.label} size="small" class="flex-1" />
					{:else}
						<span class="min-w-0 flex-1 truncate">{item.label}</span>
					{/if}
					{#if item.hint}
						<span class="shrink-0 text-foreground-muted">{item.hint}</span>
					{/if}
				</button>
			{/each}
		{/if}
	</div>

	{#if error}
		<p id={messageId} class={classes.message()}>{error}</p>
	{/if}
</div>
