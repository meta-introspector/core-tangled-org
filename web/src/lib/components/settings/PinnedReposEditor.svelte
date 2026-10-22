<script lang="ts">
	import { onDestroy, tick } from "svelte";
	import { SvelteSet } from "svelte/reactivity";
	import GripVertical from "$icon/grip-vertical";
	import Plus from "$icon/plus";
	import X from "$icon/x";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { addPinned, movePinned, PINNED_LIMIT, removePinned } from "#lib/api/pinning.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { fetchPinned, fetchReposPage } from "#lib/components/profile/pages.ts";
	import type { RepoCardData } from "#lib/components/profile/types.ts";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import { dropIndex, shiftFor } from "#lib/components/settings/pinnedReorder.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Combobox from "#lib/components/ui/Combobox.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";

	const SEARCH_DELAY = 150;
	const SEARCH_LIMIT = 20;

	interface Props {
		keys: string[];
		did: string;
		handle: string;
	}

	let { keys = $bindable(), did, handle }: Props = $props();

	const auth = getAuth();
	const ctx = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));

	let cards = $state<Record<string, RepoCardData>>({});
	let loadError = $state<string>();
	const requested = new SvelteSet<string>();

	// pins loaded from the record need their cards fetched, picked ones already have theirs
	$effect(() => {
		const missing = keys.filter((key) => !(key in cards) && !requested.has(key));
		if (missing.length === 0) return;
		for (const key of missing) requested.add(key);
		fetchPinned(ctx, { keys: missing, did, handle, viewerDid: auth.currentUser?.did })
			.then((found) => {
				for (const card of found) cards[card.repoDid] = card;
			})
			.catch((cause) => {
				loadError = cause instanceof Error ? cause.message : String(cause);
			});
	});

	let results = $state<RepoCardData[]>([]);
	let searching = $state(false);
	let picked = $state("");
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;

	const full = $derived(keys.length >= PINNED_LIMIT);
	const options = $derived(
		results
			.filter((repo) => repo.repoDid && !keys.includes(repo.repoDid))
			.map((repo) => ({ value: repo.repoDid, label: repo.name, hint: repo.knot }))
	);

	const search = (query: string) => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
		const controller = new AbortController();
		request = controller;
		searching = true;
		timer = setTimeout(
			async () => {
				try {
					const page = await fetchReposPage(ctx, {
						did,
						handle,
						viewerDid: auth.currentUser?.did,
						q: query || undefined,
						limit: SEARCH_LIMIT
					});
					if (!controller.signal.aborted) results = page.items;
				} catch {
					if (!controller.signal.aborted) results = [];
				}
				if (!controller.signal.aborted) searching = false;
			},
			query ? SEARCH_DELAY : 0
		);
	};

	const pin = (key: string) => {
		const repo = results.find((candidate) => candidate.repoDid === key);
		if (repo) cards[key] = repo;
		keys = addPinned(keys, key);
		picked = "";
	};

	onDestroy(() => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	});

	let items: HTMLElement[] = [];
	let grips: Record<string, HTMLElement | undefined> = {};
	let status = $state("");
	let drag = $state<{ from: number; to: number; offset: number; step: number }>();

	const labelOf = (key: string) => cards[key]?.name ?? key;

	const reorder = async (from: number, to: number) => {
		if (to < 0 || to >= keys.length || from === to) return;
		const key = keys[from];
		keys = movePinned(keys, from, to);
		status = `${labelOf(key)} moved to position ${to + 1} of ${keys.length}`;
		await tick();
		grips[key]?.focus();
	};

	const onGripKeydown = (event: KeyboardEvent, index: number) => {
		if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
		event.preventDefault();
		void reorder(index, index + (event.key === "ArrowUp" ? -1 : 1));
	};

	const onGripPointerdown = (event: PointerEvent, from: number) => {
		if (event.button !== 0 || keys.length < 2) return;
		event.preventDefault();
		const rects = items.slice(0, keys.length).map((item) => item.getBoundingClientRect());
		const centers = rects.map((rect) => rect.top + rect.height / 2);
		const step = (centers.at(-1)! - centers[0]) / (keys.length - 1);
		const startY = event.clientY;

		const move = (moveEvent: PointerEvent) => {
			const offset = moveEvent.clientY - startY;
			drag = { from, to: dropIndex(centers, centers[from] + offset), offset, step };
		};
		const finish = () => {
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", finish);
			window.removeEventListener("pointercancel", cancel);
			const landed = drag;
			drag = undefined;
			if (landed) void reorder(landed.from, landed.to);
		};
		const cancel = () => {
			drag = undefined;
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", finish);
			window.removeEventListener("pointercancel", cancel);
		};
		window.addEventListener("pointermove", move);
		window.addEventListener("pointerup", finish);
		window.addEventListener("pointercancel", cancel);
	};

	const transformFor = (index: number) => {
		if (!drag) return undefined;
		const offset =
			index === drag.from ? drag.offset : shiftFor(index, drag.from, drag.to, drag.step);
		return offset === 0 ? undefined : `translateY(${offset}px)`;
	};
</script>

<div class="flex w-full flex-col gap-xs" data-testid="pinnedReposEditor">
	<Combobox
		testid="pinPicker"
		{options}
		bind:value={picked}
		onSelect={pin}
		onSearch={search}
		loading={searching}
		disabled={full}
		icon={Plus}
		label="Pin a repository"
		placeholder={full ? `Up to ${PINNED_LIMIT} repositories can be pinned` : "Pin a repository"}
		searchPlaceholder="Search your repositories…"
		emptyLabel={searching ? "Searching…" : "No repositories found"}
	/>
	<ErrorAlert label={loadError} />

	{#if keys.length > 0}
		<ul class="flex flex-col gap-xs" aria-label="Pinned repositories">
			{#each keys as key, index (key)}
				{@const card = cards[key]}
				<li
					bind:this={items[index]}
					data-testid="pinnedRepo"
					data-key={key}
					class={[
						"relative",
						drag?.from === index
							? "z-10 shadow-regular"
							: drag && "transition-transform"
					]}
					style:transform={transformFor(index)}
				>
					{#snippet actions()}
						<div class="flex shrink-0 items-center gap-2xs">
							<button
								type="button"
								data-testid="reorder"
								bind:this={grips[key]}
								class="flex size-7 cursor-grab touch-none items-center justify-center rounded-sm text-foreground-muted hover:bg-background-subtle hover:text-foreground-default focus-visible:outline-2 active:cursor-grabbing"
								aria-label="Reorder {labelOf(
									key
								)}. Press up or down arrow to move it."
								onpointerdown={(event) => onGripPointerdown(event, index)}
								onkeydown={(event) => onGripKeydown(event, index)}
							>
								<GripVertical class="size-3.5" aria-hidden="true" />
							</button>
							<Button
								data-testid="unpin"
								variant="ghost"
								size="small"
								icon={X}
								aria-label="Unpin {labelOf(key)}"
								onclick={() => (keys = removePinned(keys, key))}
							/>
						</div>
					{/snippet}
					{#if card}
						<RepoCard
							repo={card}
							starButton={false}
							showOwner={false}
							padding="small"
							action={actions}
						/>
					{:else}
						<Card padding="small">
							<div class="flex items-center gap-sm">
								<span class="min-w-0 flex-1 truncate text-foreground-muted"
									>{key}</span
								>
								{@render actions()}
							</div>
						</Card>
					{/if}
				</li>
			{/each}
		</ul>
		<p class="typography-paragraph-small text-foreground-muted">
			Drag the handle to reorder, or focus it and use the arrow keys. {keys.length} of {PINNED_LIMIT}
			pinned.
		</p>
	{:else}
		<p class="typography-paragraph-small text-foreground-muted">
			Nothing pinned. Pinned repositories show on your profile overview.
		</p>
	{/if}
	<span class="sr-only" role="status" aria-live="polite">{status}</span>
</div>
