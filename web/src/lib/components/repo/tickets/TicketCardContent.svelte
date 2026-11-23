<script lang="ts">
	import InlineMarkdown from "#lib/components/ui/InlineMarkdown.svelte";
	import { resolve } from "$app/paths";
	import TicketInfoBar from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import type { IssueSummary, PipelineSummary, PullSummary } from "#lib/components/repo/types.ts";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import MessageSquare from "$icon/message-square";
	import { formatCount, plural } from "#lib/format.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
		pipeline?: PipelineSummary;
	}

	let { ownerHandle, repoName, ticket, isPull = false, pipeline }: Props = $props();

	const href = $derived(
		isPull
			? resolve(`/${ownerHandle}/${repoName}/pulls/${ticket.rkey}/latest` as "/")
			: resolve(`/${ownerHandle}/${repoName}/issues/${ticket.rkey}` as "/")
	);
</script>

<div class="pb-xs">
	<a {href} class="wrap-anywhere text-foreground-default hover:underline">
		{#if ticket.title.trim()}
			<span><InlineMarkdown text={ticket.title} links={false} /></span>
		{:else}
			<span class="text-foreground-subtle italic">No title supplied</span>
		{/if}
		<span class="text-foreground-muted">#{ticket.rkey}</span>
	</a>
</div>

<div class="flex items-end gap-sm">
	<div class="@container min-w-0 flex-1">
		<TicketInfoBar
			{isPull}
			state={ticket.state}
			authorHandle={ticket.authorHandle}
			authorDid={ticket.authorDid}
			createdAt={ticket.createdAt}
			labels={ticket.labels}
			compact
		/>
	</div>

	{#if pipeline}
		<div class="flex h-6 shrink-0 items-center">
			<PipelineWorkflows
				{ownerHandle}
				{repoName}
				{pipeline}
				size="regular"
				variant="symbol"
			/>
		</div>
	{/if}

	{#if ticket.commentCount > 0}
		<span
			data-testid="commentCount"
			data-count={ticket.commentCount}
			class="flex h-6 shrink-0 items-center gap-2xs whitespace-nowrap text-foreground-muted"
		>
			{formatCount(ticket.commentCount)}<span class="sr-only"
				>{` ${plural(ticket.commentCount, "comment", "comments")}`}</span
			>
			<MessageSquare class="size-3.5" aria-hidden="true" />
		</span>
	{/if}
</div>
