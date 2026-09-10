<script lang="ts">
	import CommitBodyToggle from "$lib/components/repo/CommitBodyToggle.svelte";
	import MessageSquare from "$icon/message-square";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import PipelineWorkflows from "$lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";

	interface Props {
		commit: CommitSummary;
		pipelineStatuses?: Promise<CommitStatuses>;
		showAvatar?: boolean;
		showChangeId?: boolean;
		onclick?: () => void;
		onpointerenter?: () => void;
		onpointerleave?: () => void;
	}

	let {
		commit,
		pipelineStatuses,
		showAvatar = true,
		showChangeId = true,
		onclick,
		onpointerenter,
		onpointerleave
	}: Props = $props();

	let expanded = $state(false);
	let flippedAgainst = $state<boolean | null>(null);

	const changeId = $derived(commit.changeId?.slice(0, 8));
	const flipped = $derived(flippedAgainst === showChangeId);
	const showingChangeId = $derived(flipped ? !showChangeId : showChangeId);
	const id = $derived(showingChangeId && changeId ? changeId : commit.shortHash);
</script>

<div
	role="none"
	{onpointerenter}
	{onpointerleave}
	class="grid min-h-10 flex-1 grid-cols-[5rem_minmax(0,1fr)_auto] gap-x-2 px-3"
>
	{#if changeId}
		<button
			type="button"
			class="col-start-1 row-start-1 flex h-10 cursor-pointer items-center truncate typography-monospace-regular text-foreground-muted"
			onclick={() => (flippedAgainst = flipped ? null : showChangeId)}
		>
			{id}
		</button>
	{:else}
		<span
			class="col-start-1 row-start-1 flex h-10 items-center truncate typography-monospace-regular text-foreground-muted"
		>
			{id}
		</span>
	{/if}
	<div class="col-start-2 row-start-1 flex h-10 min-w-0 items-center gap-2">
		{#if showAvatar}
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
		{/if}
		<Link {onclick} class="truncate">{commit.subject}</Link>
		{#if commit.body}
			<CommitBodyToggle {expanded} onclick={() => (expanded = !expanded)} />
		{/if}
	</div>
	<div class="col-start-3 row-start-1 flex h-10 items-center gap-2">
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
	{#if commit.body && expanded}
		<pre
			class="col-span-2 col-start-2 row-start-2 mb-2 rounded-sm bg-alpha-dark-5 px-2 py-1 typography-monospace-regular whitespace-pre-wrap">{commit.body}</pre>
	{/if}
</div>
