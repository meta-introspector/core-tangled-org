<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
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

	const load = async () => {
		if (!auth || status === "loading" || status === "loaded") return;
		status = "loading";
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

<Hovercard cardClass="w-80 p-sm" align="top-left" onIntent={load}>
	{#snippet content()}
		<div class="flex flex-col gap-xs">
			<a
				{href}
				class="flex items-start gap-xs font-medium text-foreground-default hover:underline"
			>
				<badge.Icon class="mt-0.5 size-4 shrink-0 {badge.color}" aria-hidden="true" />
				<span class="min-w-0 wrap-break-word">{ticket.title}</span>
			</a>
			<p class="flex items-center gap-2xs typography-paragraph-small text-foreground-muted">
				<span class="truncate">{ticket.repo.ownerHandle}/{ticket.repo.name}</span>
				{#if view}
					<span aria-hidden="true">·</span>
					<TimeAgo value={view.createdAt} />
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
	<a
		{href}
		class="flex max-w-56 min-w-0 items-center gap-2xs rounded-full px-xs py-3xs typography-paragraph-small text-foreground-default no-underline edge-ring-inset hover:bg-background-subtle hover:no-underline"
	>
		<badge.Icon class="size-3 shrink-0 text-foreground-muted" aria-hidden="true" />
		<span class="min-w-0 truncate">{ticket.title}</span>
	</a>
</Hovercard>
