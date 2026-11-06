<script lang="ts">
	import { resolve } from "$app/paths";
	import CommitAuthor from "#lib/components/repo/CommitAuthor.svelte";
	import CommitShaButton from "#lib/components/repo/CommitShaButton.svelte";
	import CommitSubject from "#lib/components/repo/CommitSubject.svelte";
	import { verifiedSignature } from "#lib/components/repo/commitSignature.ts";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commit: CommitSummary;
		changeIds?: string[];
		tagsByCommit?: Record<string, string[]> | Promise<Record<string, string[]>>;
		pipelineStatuses?: Promise<CommitStatuses | undefined>;
		class?: string;
	}

	let {
		ownerHandle,
		repoName,
		commit,
		changeIds,
		tagsByCommit = {},
		pipelineStatuses,
		class: className
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	let expanded = $state(false);
	const hasBody = $derived(commit.body.trim() !== "");
</script>

<div class={["px-1.5", className]}>
	<CommitSubject
		href={resolve(`${base}/commit/${commit.hash}` as "/")}
		subject={commit.subject}
		{hasBody}
		{expanded}
		ontoggle={() => (expanded = !expanded)}
	/>

	{#if hasBody && expanded}
		<p
			class="relative mt-xs typography-paragraph-small wrap-anywhere whitespace-pre-wrap text-foreground-muted"
		>
			{commit.body}
		</p>
	{/if}

	<div
		class="mt-1.25 flex flex-wrap items-center gap-xs typography-paragraph-small text-foreground-muted"
	>
		{#if commit.authorHandle || commit.authorName}
			<CommitAuthor
				name={commit.authorName}
				email={commit.authorEmail}
				did={commit.authorDid}
				handle={commit.authorHandle}
				size="small"
				class="relative"
			/>
		{/if}
		{#if commit.when}
			<Separator variant="dot" />
			<TimeAgo value={commit.when} />
		{/if}
		<Pending>
			{@const names = (await tagsByCommit)[commit.hash] ?? []}
			{#if names.length > 0}
				<Separator variant="dot" />
				{#each names as name (name)}
					<Tag color="inset" class="typography-monospace-regular" truncate title={name}
						>{name}</Tag
					>
				{/each}
			{/if}
		</Pending>
		{#if pipelineStatuses}
			<Pending>
				{@const pipeline = (await pipelineStatuses)?.[commit.hash]}
				{#if pipeline}
					<span class="relative">
						<PipelineWorkflows
							{ownerHandle}
							{repoName}
							size="mini"
							{pipeline}
							variant="symbol"
						/>
					</span>
				{/if}
			</Pending>
		{/if}
		<div class="relative ml-auto flex items-center gap-xs">
			<CommitShaButton
				hash={commit.hash}
				shortHash={commit.shortHash}
				changeId={commit.changeId}
				{changeIds}
				signature={verifiedSignature(commit)}
			/>
		</div>
	</div>
</div>
