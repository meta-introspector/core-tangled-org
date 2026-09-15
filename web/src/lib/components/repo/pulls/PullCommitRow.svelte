<script lang="ts">
	import CommitBodyToggle from "$lib/components/repo/CommitBodyToggle.svelte";
	import MessageSquare from "$icon/message-square";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import PipelineWorkflows from "$lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";

	interface Props {
		commit: CommitSummary;
		pipelineStatuses?: Promise<CommitStatuses>;
		showAvatar?: boolean;
		showChangeId?: boolean;
		onclick?: (event: MouseEvent) => void;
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
	let flipped = $state(false);

	$effect(() => {
		void showChangeId;
		flipped = false;
	});

	const changeId = $derived(commit.changeId?.slice(0, 8));
	const showingChangeId = $derived(flipped ? !showChangeId : showChangeId);
	const id = $derived(showingChangeId && changeId ? changeId : commit.shortHash);
</script>

<div
	role="none"
	{onpointerenter}
	{onpointerleave}
	class="relative grid min-h-10 flex-1 grid-cols-[5rem_minmax(0,1fr)_auto] gap-x-2 px-3"
>
	{#if onclick}
		<button
			type="button"
			class="absolute inset-x-0 top-0 h-10 cursor-pointer"
			aria-label="Show changes in {commit.shortHash}"
			{onclick}
		></button>
	{/if}
	{#if changeId}
		<button
			type="button"
			class="relative col-start-1 row-start-1 flex h-10 w-fit cursor-pointer items-center typography-monospace-regular text-foreground-muted"
			title={showChangeId ? "Show commit hashes" : "Show change IDs"}
			onclick={() => (flipped = !flipped)}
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
	<div
		class="pointer-events-none relative col-start-2 row-start-1 flex h-10 min-w-0 items-center gap-2"
	>
		{#if showAvatar}
			{#if commit.authorHandle && commit.authorDid}
				<ProfilePopover did={commit.authorDid}>
					<Avatar
						did={commit.authorDid}
						handle={commit.authorHandle}
						size="large"
						class="pointer-events-auto cursor-pointer"
					/>
				</ProfilePopover>
			{:else}
				<Avatar handle={commit.authorName} size="large" />
			{/if}
		{/if}
		<span class="truncate">{commit.subject}</span>
		{#if commit.body}
			<CommitBodyToggle
				class="pointer-events-auto"
				{expanded}
				onclick={() => (expanded = !expanded)}
			/>
		{/if}
	</div>
	<div class="pointer-events-none relative col-start-3 row-start-1 flex h-10 items-center gap-2">
		{#if pipelineStatuses}
			{#await pipelineStatuses then statuses}
				{#if statuses[commit.hash]}
					<div class="pointer-events-auto">
						<PipelineWorkflows
							ownerHandle="tangled.org"
							repoName="core"
							size="mini"
							variant="symbol"
							pipeline={statuses[commit.hash]}
						/>
					</div>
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
