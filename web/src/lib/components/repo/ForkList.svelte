<script lang="ts">
	import { resolve } from "$app/paths";
	import BookMarked from "$icon/book-marked";
	import { listRows } from "#lib/components/ui/ListPanel.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import { navigatingTo } from "#lib/navPulse.ts";
	import { repoKey, type RepoCardData } from "#lib/components/profile/types.ts";

	let { forks, class: className }: { forks: RepoCardData[]; class?: string } = $props();
</script>

<div class={[listRows, className]}>
	{#each forks as repo (repoKey(repo))}
		{@const href = resolve(`/${repo.ownerHandle}/${repo.name}` as "/")}
		<div
			class={clickableRow({
				class: ["flex items-center gap-sm px-md py-sm", navigatingTo(href) && "row-breathe"]
			})}
			{@attach rowLink}
		>
			<BookMarked class="size-3.5 shrink-0 text-foreground-subtle" aria-hidden="true" />
			<RowLink {href} class="min-w-0 flex-1 truncate">
				{repo.ownerHandle}/{repo.name}
			</RowLink>
			<span
				class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted"
			>
				Forked <TimeAgo value={repo.createdAt} variant="full" />
			</span>
		</div>
	{/each}
</div>
