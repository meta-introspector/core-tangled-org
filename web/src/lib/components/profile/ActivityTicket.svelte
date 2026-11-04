<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Button from "#lib/components/ui/Button.svelte";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import { labelChip } from "#lib/components/repo/LabelSummary.svelte";
	import type { Label } from "#lib/components/repo/LabelPanel.svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { labelsOfTokens, listLabelDefinitions } from "#lib/api/labels.ts";
	import { getTicketView, type TicketViewDetailed } from "#lib/api/records.ts";
	import { repoPath } from "#lib/components/profile/profileActivityChart.ts";
	import type { ActivityIssue, ActivityPull } from "#lib/components/profile/types.ts";

	let { ticket, kind }: { ticket: ActivityIssue | ActivityPull; kind: "issues" | "pulls" } =
		$props();

	const auth = getAuth();
	const publicBobbinUrl = page.data.publicConfig?.bobbinUrl;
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
	const listPath = $derived(`${repoPath(ticket.repo)}/${kind}`);
	const href = $derived(resolve(`${listPath}/${ticket.rkey}` as "/"));

	let status = $state<"idle" | "loading" | "loaded" | "error">("idle");
	let view = $state<TicketViewDetailed | null>(null);
	let labels = $state<Label[]>([]);

	const load = async () => {
		const bobbinUrl = auth?.bobbinUrl ?? publicBobbinUrl;
		if (!bobbinUrl || status === "loading" || status === "loaded") return;
		status = "loading";
		try {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			view = await getTicketView(ctx, ticket.uri);
			if (view.tangledLabels?.length) {
				const definitions = await listLabelDefinitions(ctx, ticket.repo.repoDid).catch(
					() => []
				);
				labels = labelsOfTokens(
					definitions,
					ticket.repo.repoDid,
					view.tangledLabels,
					resolve(listPath as "/")
				).map(({ key, name, color }) => ({ key, name, color }));
			}
			status = "loaded";
		} catch {
			status = "error";
		}
	};
</script>

<Hovercard class="flex w-full min-w-0" cardClass="w-80 p-sm" align="top-left" onIntent={load}>
	{#snippet content()}
		<div class="flex flex-col gap-xs">
			<a
				{href}
				class="flex items-start gap-xs font-medium text-foreground-default hover:underline"
			>
				<badge.Icon class="mt-1 size-3.5 shrink-0 {badge.color}" aria-hidden="true" />
				<span class="min-w-0 wrap-break-word">
					<bdi>{ticket.title}</bdi>
					<span class="font-normal text-foreground-muted">#{ticket.rkey}</span>
				</span>
			</a>
			{#if status === "loaded"}
				{#if view?.body?.text}
					<p
						class="line-clamp-2 typography-paragraph-small wrap-break-word whitespace-pre-line text-foreground-muted"
					>
						{view.body.text}
					</p>
				{/if}
				{#if labels.length}
					<div class="flex flex-wrap gap-2xs">
						{#each labels as label (label.key)}
							<span
								class={labelChip({
									class: "gap-2xs px-2xs py-px typography-paragraph-mini whitespace-nowrap"
								})}
							>
								<ColorBall color={label.color} />
								{label.name}
							</span>
						{/each}
					</div>
				{/if}
			{:else if status === "loading"}
				<div class="flex animate-pulse flex-col gap-2xs">
					<div class="h-3 rounded-md bg-background-subtle"></div>
					<div class="h-3 w-2/3 rounded-md bg-background-subtle"></div>
				</div>
			{/if}
		</div>
	{/snippet}
	<Button
		variant="ghost"
		size="small"
		{href}
		class="w-full min-w-0 justify-start text-foreground-default [--btn-press:0.995] *:w-full *:justify-start"
	>
		<badge.Icon class="size-3 shrink-0 text-foreground-subtle" aria-hidden="true" />
		<bdi class="min-w-0 truncate">{ticket.title}</bdi>
		<TimeAgo
			value={ticket.createdAt}
			class="ms-auto shrink-0 ps-sm whitespace-nowrap text-foreground-muted tabular-nums"
		/>
	</Button>
</Hovercard>
