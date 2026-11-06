<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import MessageSquare from "$icon/message-square";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import DiffStatPill from "#lib/components/repo/DiffStatPill.svelte";
	import type { DiffStat } from "#lib/api/diff.ts";
	import { formatCount, plural } from "#lib/format.ts";
	import { loadPullStat } from "#lib/components/profile/activityPullStat.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { getTicketView, type TicketViewDetailed } from "#lib/api/records.ts";
	import { repoPath } from "#lib/components/profile/profileActivityChart.ts";
	import type { ActivityIssue, ActivityPull } from "#lib/components/profile/types.ts";

	let { ticket, kind }: { ticket: ActivityIssue | ActivityPull; kind: "issues" | "pulls" } =
		$props();

	const auth = getAuth();
	const badge = $derived(
		kind === "issues"
			? ticket.state === "open"
				? { Icon: CircleDot, color: "text-foreground-success" }
				: { Icon: Ban, color: "text-foreground-subtle" }
			: ticket.state === "open"
				? { Icon: GitPullRequest, color: "text-foreground-success" }
				: ticket.state === "merged"
					? { Icon: GitMerge, color: "text-foreground-info" }
					: { Icon: GitPullRequestClosed, color: "text-foreground-muted" }
	);
	const href = $derived(resolve(`${repoPath(ticket.repo)}/${kind}/${ticket.rkey}` as "/"));

	let status = $state<"idle" | "loading" | "loaded" | "error">("idle");
	let view = $state<TicketViewDetailed | null>(null);
	let stat = $state<DiffStat>();

	const load = async () => {
		if (!auth || status === "loading" || status === "loaded") return;
		status = "loading";
		if (kind === "pulls")
			loadPullStat(
				{
					bobbinUrl: auth.bobbinUrl,
					ssrDiffMaxBytes:
						(page.data.publicConfig?.ssrDiffMaxBytes as number | undefined) ?? 0
				},
				ticket as ActivityPull
			).then((result) => (stat = result));
		try {
			view = await getTicketView(
				createBobbinClient({ serviceUrl: auth.bobbinUrl }),
				ticket.uri
			);
			status = "loaded";
		} catch {
			status = "error";
		}
	};
</script>

<Hovercard
	class="-mx-xs max-w-[calc(100%+2*var(--spacing-xs))] min-w-0"
	cardClass="w-80 p-sm"
	align="top-left"
	onIntent={load}
>
	{#snippet content()}
		<div class="flex flex-col gap-xs">
			<p class="flex items-start gap-xs font-medium text-foreground-default">
				<badge.Icon class="mt-0.5 size-4 shrink-0 {badge.color}" aria-hidden="true" />
				<span class="min-w-0 wrap-break-word">{ticket.title}</span>
			</p>
			<p class="flex items-center gap-xs typography-paragraph-small text-foreground-muted">
				<span class="flex min-w-0 items-center gap-2xs">
					<Avatar
						did={ticket.repo.ownerDid}
						handle={ticket.repo.ownerHandle}
						size="mini"
						class="size-3.5"
					/>
					<span class="truncate">{ticket.repo.ownerHandle}/{ticket.repo.name}</span>
				</span>
				<TimeAgo value={ticket.createdAt} class="shrink-0" />
				{#if ticket.commentCount > 0}
					<span class="flex shrink-0 items-center gap-2xs">
						<MessageSquare class="size-3" aria-hidden="true" />
						{formatCount(ticket.commentCount)}<span class="sr-only"
							>{` ${plural(ticket.commentCount, "comment", "comments")}`}</span
						>
					</span>
				{/if}
				{#if stat}
					<DiffStatPill {stat} variant="flat" size="small" class="ml-auto shrink-0" />
				{/if}
			</p>
			{#if status === "loaded" && view?.body?.text}
				<p
					class="line-clamp-4 border-t border-border-subtle pt-xs typography-paragraph-small wrap-break-word whitespace-pre-line text-foreground-default"
				>
					{view.body.text}
				</p>
			{:else if status === "loading"}
				<div
					class="flex animate-pulse flex-col gap-2xs border-t border-border-subtle pt-xs"
				>
					<div class="h-3 rounded-md bg-background-subtle"></div>
					<div class="h-3 w-2/3 rounded-md bg-background-subtle"></div>
				</div>
			{/if}
		</div>
	{/snippet}
	<Button
		{href}
		variant="ghost"
		class="flex min-h-0 min-w-0 justify-start gap-xs px-xs py-2xs text-foreground-default"
	>
		<badge.Icon class="size-3.5 shrink-0 {badge.color}" aria-hidden="true" />
		<span class="min-w-0 truncate">{ticket.title}</span>
	</Button>
</Hovercard>
