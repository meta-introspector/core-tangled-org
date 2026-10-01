<script lang="ts">
	import { untrack } from "svelte";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import Input from "$lib/components/ui/Input.svelte";
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import PagedList from "$lib/components/profile/PagedList.svelte";
	import {
		createOffsetPager,
		discoveredPageCount,
		pageCount
	} from "$lib/components/profile/pagination.svelte";
	import { PROFILE_PAGE_LIMIT, fetchReposPage } from "$lib/components/profile/pages";
	import repoRepocardWithStarButton from "$lib/bones/repo-repocard--with-star-button.bones.json";
	import { repoKey, type RepoCardData } from "$lib/components/profile/types";
	import Search from "$icon/search";
	import X from "$icon/x";
	import { buttonIcon } from "$lib/components/ui/Button.svelte";

	interface Props {
		initial: RepoCardData[];
		total: number;
		did: string;
		handle: string;
	}

	let { initial, total, did, handle }: Props = $props();

	const auth = getAuth();

	let searchQuery = $derived(page.url.searchParams.get("q") ?? "");
	let queryValue = $derived(searchQuery);
	const hasQuery = $derived(queryValue.length > 0);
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
	title="Repositories"
	rowCapture={repoRepocardWithStarButton}
	key={repoKey}
	emptyMessage={searchQuery
		? `No repositories match "${searchQuery}".`
		: "No repositories found."}
>
	{#snippet header()}
		<form class="relative mb-sm flex" method="GET">
			<input type="hidden" name="tab" value="repos" />
			<div class="relative flex flex-1">
				<Input
					name="q"
					bind:value={queryValue}
					placeholder="Search repositories..."
					class="flex-1 rounded-l rounded-r-none pr-3xl pl-sm"
				/>
				<a
					href={resolve(`${page.url.pathname}?tab=repos` as "/")}
					class={[
						"absolute top-1/2 right-3 -translate-y-1/2 text-foreground-subtle hover:text-foreground-default",
						hasQuery ? "block" : "hidden"
					]}
				>
					<X class={buttonIcon({ size: "regular" })} />
				</a>
			</div>
			<button
				type="submit"
				class="rounded-r border border-l-0 border-border-default bg-background-default p-xs text-foreground-subtle hover:bg-background-subtle hover:text-foreground-default"
			>
				<Search class={buttonIcon({ size: "regular" })} />
			</button>
		</form>
	{/snippet}
	{#snippet row(repo)}
		<RepoCard {repo} showOwner={false} uniformHeight />
	{/snippet}
</PagedList>
