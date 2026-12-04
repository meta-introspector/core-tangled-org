<script lang="ts">
	import { onDestroy, tick } from "svelte";
	import { SvelteMap } from "svelte/reactivity";
	import getCaretCoordinates from "textarea-caret";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { resolveActor } from "#lib/api/actorIdentity.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { listCollaborators } from "#lib/api/collaborators.ts";
	import { httpStatusFor } from "#lib/api/load.ts";
	import { didFromUri } from "#lib/api/uri.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import {
		TICKET_STATE_ICONS,
		TICKET_STATE_TEXT
	} from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import User from "#lib/components/ui/User.svelte";
	import { tagInput } from "#lib/components/ui/TagInput.svelte";
	import { applyEdit, findTrigger, type Trigger } from "#lib/components/ui/markdownFormat.ts";
	import { frequentMentions, watchMentionHistory } from "#lib/components/ui/mentionHistory.ts";
	import { getMentionPeople, type MentionPerson } from "#lib/components/ui/mentionPeople.ts";
	import { matchCommands, type Tool } from "#lib/components/ui/markdownTools.ts";
	import {
		filterTickets,
		linkTicket,
		loadTickets,
		mentionSuggestions,
		mentionTicket,
		suggestUsers,
		type Suggestion,
		type TicketSuggestion,
		type UserSuggestion
	} from "#lib/components/ui/markdownSuggestions.ts";

	const VIEWPORT_INSET = 8;
	const PANEL_GAP = 4;
	const SEARCH_DELAY = 150;

	interface CommandItem {
		kind: "command";
		key: string;
		tool: Tool;
	}

	type Item = Suggestion | CommandItem;

	interface Props {
		textarea?: HTMLTextAreaElement;
		listId: string;
		commands?: Tool[];
		oncommand?: (tool: Tool) => void;
	}

	let { textarea, listId, commands, oncommand }: Props = $props();

	const bobbinUrl = $derived(page.data.publicConfig?.bobbinUrl as string | undefined);
	const bobbin = $derived(bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : undefined);
	const repo = $derived(page.data.repo as Promise<RepoInfo> | RepoInfo | undefined);
	const slots = tagInput({ size: "regular" });
	const auth = getAuth();
	const mentionPeople = getMentionPeople();

	let trigger = $state<Trigger | null>(null);
	let items = $state<Item[]>([]);
	let status = $state<"loading" | "ready" | "failed">("ready");
	let activeIndex = $state(0);
	let position = $state<{ left: number; top?: number; bottom?: number }>({ left: 0 });
	let panelEl = $state<HTMLElement>();
	let dismissedAt = -1;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;
	const tickets = new SvelteMap<string, Promise<TicketSuggestion[]>>();
	let collaborators:
		{ repo: typeof repo; bobbin: typeof bobbin; people: Promise<MentionPerson[]> } | undefined;
	const loadedPeople = new WeakMap<Promise<MentionPerson[]>, MentionPerson[]>();

	const open = $derived(
		trigger !== null &&
			(items.length > 0 ||
				(trigger.char !== "/" && (status !== "ready" || trigger.query !== "")))
	);

	const cancel = () => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	};

	export const close = () => {
		cancel();
		trigger = null;
		items = [];
		status = "ready";
	};

	const currentRepoTickets = async () => {
		const info = await repo;
		if (!info?.repoDid || !bobbin) return [];
		return loadTickets(bobbin, info.repoDid, mentionTicket);
	};

	const otherRepoTickets = async (slug: string) => {
		const [owner, name] = slug.split("/");
		if (!bobbin) return [];
		const view = await resolveActor(bobbin, owner, name).then(
			({ repo }) => repo,
			(cause) => {
				if (httpStatusFor(cause) === 404) return undefined;
				throw cause;
			}
		);
		if (!view) return [];
		return loadTickets(
			bobbin,
			didFromUri(view.uri),
			linkTicket(slug, `${page.url.origin}${resolve(`/${owner}/${name}` as "/")}`)
		);
	};

	const ticketList = (slug?: string) => {
		const key = slug?.toLowerCase() ?? "";
		let list = tickets.get(key);
		if (!list) {
			list = slug ? otherRepoTickets(slug) : currentRepoTickets();
			tickets.set(key, list);
			list.catch(() => tickets.delete(key));
		}
		return list;
	};

	const collaboratorList = () => {
		const source = repo;
		const ctx = bobbin;
		if (!source || !ctx) return undefined;
		if (collaborators?.repo === source && collaborators.bobbin === ctx)
			return collaborators.people;
		const people = Promise.resolve(source).then((info) =>
			info ? listCollaborators(ctx, info) : []
		);
		collaborators = { repo: source, bobbin: ctx, people };
		people.catch(() => {
			if (collaborators?.people === people) collaborators = undefined;
		});
		return people;
	};

	const searchMentions = (query: string, signal: AbortSignal) => {
		const viewer = auth?.currentDid ?? undefined;
		let history = frequentMentions(viewer);
		const known = mentionPeople?.known() ?? [];
		const ctx = bobbin;
		let resolved: MentionPerson[] = [];
		let members: MentionPerson[] = [];
		let matches: UserSuggestion[] = [];
		let failed = false;
		let pending = query && ctx ? 1 : 0;

		const show = () => {
			if (signal.aborted) return;
			const selected = activeIndex > 0 ? items[activeIndex]?.key : undefined;
			items = mentionSuggestions(
				query,
				viewer,
				[...known, ...resolved],
				history,
				members,
				matches
			);
			activeIndex = Math.max(
				0,
				items.findIndex((item) => item.key === selected)
			);
			status = pending ? "loading" : failed ? "failed" : "ready";
		};
		const finish = () => {
			pending--;
			show();
		};
		if (viewer) {
			const unwatch = watchMentionHistory(viewer, () => {
				history = frequentMentions(viewer);
				show();
			});
			signal.addEventListener("abort", unwatch, { once: true });
		}
		const loadPeople = (
			source: Promise<MentionPerson[]> | undefined,
			apply: (people: MentionPerson[]) => void
		) => {
			if (!source) return;
			const loaded = loadedPeople.get(source);
			if (loaded) {
				apply(loaded);
				return;
			}
			pending++;
			void source.then((people) => {
				loadedPeople.set(source, people);
				apply(people);
				finish();
			}, finish);
		};
		loadPeople(collaboratorList(), (people) => (members = people));
		loadPeople(mentionPeople?.resolve?.(), (people) => (resolved = people));
		show();

		if (query && ctx) {
			timer = setTimeout(() => {
				void suggestUsers(ctx, query, signal)
					.then(
						(people) => (matches = people),
						() => (failed = true)
					)
					.then(finish);
			}, SEARCH_DELAY);
		}
	};

	const settle = async (controller: AbortController, pending: Promise<Suggestion[]>) => {
		try {
			const result = await pending;
			if (controller.signal.aborted) return;
			items = result;
			status = "ready";
		} catch {
			if (controller.signal.aborted) return;
			items = [];
			status = "failed";
		}
	};

	const search = (next: Trigger) => {
		cancel();
		const controller = new AbortController();
		request = controller;
		activeIndex = 0;
		if (next.char === "/") {
			items = matchCommands(commands ?? [], next.query).map((tool) => ({
				kind: "command",
				key: tool.label,
				tool
			}));
			status = "ready";
			return;
		}
		if (next.char === "#") {
			status = "loading";
			void settle(
				controller,
				ticketList(next.repo).then((all) => filterTickets(all, next.query))
			);
			return;
		}
		searchMentions(next.query, controller.signal);
	};

	const place = (from: number) => {
		if (!textarea) return;
		const caret = getCaretCoordinates(textarea, from);
		const rect = textarea.getBoundingClientRect();
		const caretTop = rect.top + caret.top - textarea.scrollTop;
		const caretBottom = caretTop + caret.height;
		const viewport = document.documentElement;
		const panelHeight = panelEl?.offsetHeight ?? 0;
		const panelWidth = panelEl?.offsetWidth ?? 0;
		const left = Math.max(
			VIEWPORT_INSET,
			Math.min(
				rect.left + caret.left - textarea.scrollLeft,
				viewport.clientWidth - panelWidth - VIEWPORT_INSET
			)
		);
		const fitsBelow = caretBottom + PANEL_GAP + panelHeight <= viewport.clientHeight;
		position =
			fitsBelow || caretTop < viewport.clientHeight - caretBottom
				? { left, top: caretBottom + PANEL_GAP }
				: { left, bottom: viewport.clientHeight - caretTop + PANEL_GAP };
	};

	export const refresh = () => {
		const next =
			textarea && textarea.selectionStart === textarea.selectionEnd
				? findTrigger(textarea.value, textarea.selectionStart)
				: null;
		const available =
			next &&
			(next.char === "/"
				? commands !== undefined
				: next.char === "#" && !next.repo
					? repo !== undefined
					: bobbin !== undefined);
		if (!next || !available || next.from === dismissedAt) {
			if (!next || next.from !== dismissedAt) dismissedAt = -1;
			if (trigger) close();
			return;
		}
		const changed =
			trigger?.char !== next.char ||
			trigger.query !== next.query ||
			trigger.repo !== next.repo;
		trigger = next;
		if (changed) search(next);
		place(next.from);
	};

	const select = (item: Item) => {
		if (!textarea || !trigger) return;
		if (item.kind === "command") {
			applyEdit(textarea, {
				from: trigger.from,
				to: trigger.to,
				insert: "",
				selectionStart: trigger.from,
				selectionEnd: trigger.from
			});
			close();
			oncommand?.(item.tool);
			return;
		}
		const from = trigger.from;
		const caret = from + item.insert.length;
		applyEdit(textarea, {
			from,
			to: trigger.to,
			insert: item.insert,
			selectionStart: caret,
			selectionEnd: caret
		});
		close();
	};

	export const activeDescendant = () =>
		open && items[activeIndex] ? `${listId}-${activeIndex}` : undefined;

	const revealActive = async () => {
		await tick();
		document.getElementById(`${listId}-${activeIndex}`)?.scrollIntoView({ block: "nearest" });
	};

	export const keydown = (event: KeyboardEvent): boolean => {
		if (!open || !trigger) return false;
		switch (event.key) {
			case "ArrowDown":
				if (items.length === 0) return false;
				activeIndex = (activeIndex + 1) % items.length;
				void revealActive();
				break;
			case "ArrowUp":
				if (items.length === 0) return false;
				activeIndex = (activeIndex - 1 + items.length) % items.length;
				void revealActive();
				break;
			case "Enter":
			case "Tab": {
				const item = items[activeIndex];
				if (!item) return false;
				select(item);
				break;
			}
			case "Escape":
				event.stopPropagation();
				dismissedAt = trigger.from;
				close();
				break;
			default:
				return false;
		}
		event.preventDefault();
		return true;
	};

	$effect(() => {
		const panel = panelEl;
		if (!panel) return;
		const shown = panel.matches(":popover-open");
		if (open && !shown) panel.showPopover();
		else if (!open && shown) panel.hidePopover();
	});

	$effect(() => {
		const from = trigger?.from;
		if (!open || from === undefined) return;
		void items.length;
		place(from);
		const reposition = () => place(from);
		window.addEventListener("scroll", reposition, true);
		window.addEventListener("resize", reposition);
		return () => {
			window.removeEventListener("scroll", reposition, true);
			window.removeEventListener("resize", reposition);
		};
	});

	onDestroy(cancel);
</script>

<div
	bind:this={panelEl}
	popover="manual"
	style:left="{position.left}px"
	style:top={position.top === undefined ? "auto" : `${position.top}px`}
	style:bottom={position.bottom === undefined ? "auto" : `${position.bottom}px`}
	class={slots.panel({
		class: "typography-paragraph-regular shadow-regular dark:shadow-none"
	})}
>
	<div
		id={listId}
		role="listbox"
		aria-label={trigger?.char === "/" ? "Formatting" : "Suggestions"}
		class={slots.options()}
	>
		{#if items.length > 0}
			{#each items as item, index (item.key)}
				<button
					id={`${listId}-${index}`}
					type="button"
					role="option"
					tabindex={-1}
					aria-selected={index === activeIndex}
					class={slots.option()}
					data-active={index === activeIndex || undefined}
					onpointerdown={(event) => event.preventDefault()}
					onpointermove={() => (activeIndex = index)}
					onclick={() => select(item)}
				>
					{#if item.kind === "command"}
						{@const Icon = item.tool.icon}
						<Icon class="size-3.5 shrink-0" aria-hidden="true" />
						<span class={slots.optionLabel()}>{item.tool.label}</span>
					{:else if item.kind === "user"}
						<User did={item.did} handle={item.handle} class="flex-1" />
					{:else}
						{@const kind = item.isPull ? "pull" : "issue"}
						{@const Icon = TICKET_STATE_ICONS[kind][item.state]}
						<Icon
							class="size-3.5 shrink-0 {TICKET_STATE_TEXT[kind][item.state]}"
							aria-hidden="true"
						/>
						<span class={slots.optionLabel()}>{item.title}</span>
						<span class="shrink-0 text-foreground-subtle">#{item.rkey}</span>
					{/if}
				</button>
			{/each}
		{:else if status === "loading"}
			<p class={slots.empty()}>Searching…</p>
		{:else if status === "failed"}
			<p class={slots.empty()}>Couldn’t load suggestions</p>
		{:else}
			<p class={slots.empty()}>No matches</p>
		{/if}
	</div>
</div>
