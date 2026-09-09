<script lang="ts">
	import CommitBodyToggle from "$lib/components/repo/CommitBodyToggle.svelte";
	import MessageSquare from "$icon/message-square";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import PipelineWorkflows from "$lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";

	interface Props {
		commit: CommitSummary;
		pipelineStatuses?: Promise<CommitStatuses>;
		highlight?: boolean;
		showChangeId?: boolean;
		onclick?: () => void;
		onpointerenter?: () => void;
		onpointerleave?: () => void;
	}

	let {
		commit,
		pipelineStatuses,
		highlight = false,
		showChangeId = true,
		onclick,
		onpointerenter,
		onpointerleave
	}: Props = $props();

	let expanded = $state(false);
	let flipped = $state(false);

	const short = (id: string) => id.slice(0, 8);

	const swappable = $derived(commit.changeId !== undefined);
	const asChange = $derived(swappable && showChangeId !== flipped);
	const label = $derived(asChange && commit.changeId ? short(commit.changeId) : commit.shortHash);
</script>

<div role="none" {onpointerenter} {onpointerleave} class="flex min-h-10 flex-1 px-3">
	<div class="grid min-h-10 flex-1 grid-cols-[6rem_minmax(0,1fr)] gap-x-2">
		<div class="col-start-1 row-start-1 flex h-10 items-center">
			{#if swappable}
				<button
					type="button"
					class="cursor-pointer"
					title={asChange ? "Show the commit hash" : "Show the change ID"}
					onclick={() => (flipped = !flipped)}
				>
					<Tag
						class="py-1 typography-monospace-small"
						color={highlight ? "highlight" : "default"}
					>
						{label}
					</Tag>
				</button>
			{:else}
				<Tag
					class="py-1 typography-monospace-small"
					color={highlight ? "highlight" : "default"}
				>
					{label}
				</Tag>
			{/if}
		</div>
		<div class="col-start-2 row-start-1 flex h-10 min-w-0 items-center gap-2">
			{#if commit.authorHandle && commit.authorDid}
				<ProfilePopover did={commit.authorDid}>
					<Avatar
						did={commit.authorDid}
						handle={commit.authorHandle}
						size="large"
						class="cursor-pointer"
					/>
				</ProfilePopover>
			{:else}
				<Avatar handle={commit.authorName} size="large" />
			{/if}
			<Link {onclick} class="truncate">{commit.subject}</Link>
			{#if commit.body}
				<CommitBodyToggle {expanded} onclick={() => (expanded = !expanded)} />
			{/if}
		</div>

		{#if commit.body && expanded}
			<pre
				class="col-start-2 row-start-2 mb-2 rounded-sm bg-background-subtle px-2 py-1 typography-monospace-regular whitespace-pre-wrap">{commit.body}</pre>
		{/if}
	</div>
	<div class="flex h-10 items-center gap-2">
		{#if pipelineStatuses}
			{#await pipelineStatuses then statuses}
				{#if statuses[commit.hash]}
					<PipelineWorkflows
						ownerHandle="tangled.org"
						repoName="core"
						size="mini"
						variant="symbol"
						pipeline={statuses[commit.hash]}
					/>
				{/if}
			{/await}
			<Separator variant="dot" class="text-foreground-muted" />
		{/if}
		{#if commit.commentCount !== undefined}
			<div class="flex items-center gap-2 px-1 text-foreground-muted">
				<span>{commit.commentCount}</span>
				<MessageSquare class="size-4" />
			</div>
		{/if}
	</div>
</div>
