<script lang="ts">
	import { untrack } from "svelte";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import PagedList from "../PagedList.svelte";
	import { createOffsetPager, discoveredPageCount, pageCount } from "../pagination.svelte";
	import { PROFILE_PAGE_LIMIT, fetchReposPage } from "../pages";
	import repoRepocardWithStarButton from "$lib/bones/repo-repocard--with-star-button.bones.json";
	import { repoKey, type RepoCardData } from "../types";
	import Search from "$icon/search";
	import X from "$icon/x";

	interface Props {
		initial: RepoCardData[];
		total: number;
		did: string;
		handle: string;
	}

	let { initial, total, did, handle }: Props = $props();

	const auth = getAuth();

	let searchQuery = $derived(page.url.searchParams.get("q") ?? "");
	const pager = createOffsetPager(
		untrack(() => initial),
		PROFILE_PAGE_LIMIT,
		(offset) => {
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			return fetchReposPage(ctx, {
				did,
				handle,
				viewerDid: auth.currentDid ?? undefined,
				q: searchQuery || undefined,
				offset
			}).then((p) => p.items);
		}
	);
	// search doesn't return a total count
	const listed = $derived(searchQuery ? undefined : total);
	const pages = $derived(
		searchQuery
			? discoveredPageCount(pager.state.page, pager.hasNext)
			: pageCount(total, PROFILE_PAGE_LIMIT)
	);
</script>

<PagedList
	{pager}
	{pages}
	total={listed}
	rowCapture={repoRepocardWithStarButton}
	key={repoKey}
	emptyMessage={searchQuery
		? `No repositories match "${searchQuery}".`
		: "No repositories found."}
>
	{#snippet header()}
		<div class="mb-4">
			<form class="relative flex" method="GET">
				<input type="hidden" name="tab" value="repos" />
				<div class="relative flex flex-1">
					<input
						class="peer flex-1 rounded-l border border-border-default bg-background-default py-1.5 pr-10 pl-3 outline-none focus:border-border-strong focus:ring-1 focus:ring-border-strong"
						type="text"
						name="q"
						value={searchQuery}
						placeholder="Search repositories..."
					/>
					<a
						href={resolve(`${page.url.pathname}?tab=repos` as "/")}
						class="absolute top-1/2 right-3 hidden -translate-y-1/2 text-foreground-subtle peer-not-placeholder-shown:block hover:text-foreground-default"
					>
						<X class="size-4" />
					</a>
				</div>
				<button
					type="submit"
					class="rounded-r border border-l-0 border-border-default bg-background-default p-2 text-foreground-subtle hover:bg-background-subtle hover:text-foreground-default"
				>
					<Search class="size-4" />
				</button>
			</form>
		</div>
	{/snippet}
	{#snippet row(repo)}
		<RepoCard {repo} showOwner={false} />
	{/snippet}
</PagedList>
