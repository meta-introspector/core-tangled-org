<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import { tv } from "tailwind-variants";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { recentPath } from "#lib/components/timeline/recents.ts";
	import type { RecentItemData } from "#lib/components/timeline/types.ts";

	let { item }: { item: RecentItemData } = $props();

	const badgeColor = tv({
		base: "text-foreground-subtle",
		variants: {
			kind: {
				repo: "",
				issue: "",
				pull: ""
			},
			open: {
				true: "",
				false: ""
			},
			state: {
				open: "",
				completed: "",
				closed: ""
			}
		},
		compoundVariants: [
			{ kind: "issue", open: true, class: "text-foreground-success" },
			{ kind: "pull", state: "open", class: "text-foreground-success" },
			{ kind: "pull", state: "completed", class: "text-foreground-info" },
			{ kind: "pull", state: "closed", class: "text-foreground-muted" }
		]
	});

	// issue and pull rows put a circled glyph where a repo row puts an avatar.
	// merged uses the info colour the pull pills already use, not the appview's
	// raw purple, which this design system has no token for.
	const badge = $derived.by(() => {
		switch (item.kind) {
			case "issue":
				return {
					Icon: item.open ? CircleDot : Ban,
					color: badgeColor({ kind: "issue", open: item.open })
				};
			case "pull":
				return {
					Icon:
						item.state === "open"
							? GitPullRequest
							: item.state === "completed"
								? GitMerge
								: GitPullRequestClosed,
					color: badgeColor({ kind: "pull", state: item.state })
				};
			default:
				return { Icon: CircleDot, color: badgeColor({ kind: "repo" }) };
		}
	});

	const href = $derived(resolve(recentPath(item) as "/"));
</script>

<!-- the title link carries the test id, so a test can read where the row goes -->
<div
	class={clickableRow({
		hover: "none",
		class: "relative grid grid-cols-[--spacing(5.25)_1fr_auto] grid-rows-2 gap-x-sm overflow-hidden rounded-[calc(var(--radius-md)-var(--spacing-2xs))] px-xs py-xs typography-paragraph-small hover:bg-background-canvas dark:hover:bg-background-inset"
	})}
	{@attach rowLink}
>
	{#if item.kind === "repo"}
		<span class="relative z-10 col-start-1 row-span-2 row-start-1 self-center">
			<Avatar did={item.ownerDid} handle={item.ownerHandle} />
		</span>
		<RowLink
			{href}
			data-testid="recentItem"
			data-kind={item.kind}
			class="col-start-2 row-span-2 row-start-1 self-center truncate font-medium"
		>
			{item.ownerHandle}/{item.name}
		</RowLink>
		<TimeAgo
			value={item.visited}
			class="col-start-3 row-span-2 row-start-1 shrink-0 self-center text-foreground-subtle"
		/>
	{:else}
		<span
			class="relative z-10 col-start-1 row-span-2 row-start-1 flex size-5.25 shrink-0 items-center justify-center self-center rounded-full border border-border-default bg-background-default {badge.color}"
		>
			<badge.Icon class="size-3" aria-hidden="true" />
		</span>
		<RowLink
			{href}
			data-testid="recentItem"
			data-kind={item.kind}
			class="col-start-2 row-start-1 truncate"
		>
			{item.title}
		</RowLink>
		<span class="col-start-2 row-start-2 truncate text-foreground-subtle">
			{item.ownerHandle}/{item.repoName}
		</span>
		<TimeAgo
			value={item.visited}
			class="col-start-3 row-start-1 shrink-0 self-center text-foreground-subtle"
		/>
	{/if}
</div>
