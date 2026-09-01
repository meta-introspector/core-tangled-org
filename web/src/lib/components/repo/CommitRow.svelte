<script lang="ts">
	import { resolve } from "$app/paths";
	import Ellipsis from "$icon/ellipsis";
	import FolderCode from "$icon/folder-code";
	import Button from "$lib/components/ui/Button.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import User from "$lib/components/ui/User.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import PipelineWorkflows from "./pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "./types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commit: CommitSummary;
		tagsByCommit?: Record<string, string[]> | Promise<Record<string, string[]>>;
		pipelineStatuses?: Promise<CommitStatuses>;
		class?: string;
	}

	let {
		ownerHandle,
		repoName,
		commit,
		tagsByCommit,
		pipelineStatuses,
		class: className
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const commitHref = $derived(resolve(`${base}/commit/${commit.hash}` as "/"));
	const treeHref = $derived(resolve(`${base}/tree/${commit.hash}` as "/"));

	let expanded = $state(false);
</script>

{#snippet author()}
	<span class="flex min-w-0 items-center gap-1">
		<!-- an author we resolved to an account gets their handle and a link to it.
		a plain email address resolves to nobody, so the git name stays and the chip
		mails them instead -->
		{#if commit.authorHandle}
			<User did={commit.authorDid} handle={commit.authorHandle} class="min-w-0" link />
		{:else if commit.authorName && commit.authorEmail && !commit.authorDid}
			<a
				href="mailto:{commit.authorEmail}"
				class="inline-flex min-w-0 items-center text-inherit hover:underline"
			>
				<User handle={commit.authorName} class="min-w-0" />
			</a>
		{:else}
			<User did={commit.authorDid} handle={commit.authorName} class="min-w-0" />
		{/if}
	</span>
{/snippet}

{#snippet sha()}
	<a
		href={commitHref}
		title={commit.changeId ? `jj change id: ${commit.changeId}` : undefined}
		class="rounded-sm bg-background-inset px-1 typography-monospace-small text-foreground-default no-underline hover:underline"
	>
		{commit.shortHash}
	</a>
{/snippet}

{#snippet actions()}
	<span class="flex items-center gap-2">
		<div class="flex flex-row gap-0">
			<CopyButton
				value={commit.hash}
				label="Copy SHA"
				title="Copy SHA"
				class="fill-foreground-muted stroke-foreground-muted text-foreground-muted"
			/>
			<Button
				variant="ghost"
				size="small"
				href={treeHref}
				title="Browse repository at this commit"
				aria-label="Browse repository at this commit"
				icon={FolderCode}
				class="fill-foreground-muted stroke-foreground-muted text-foreground-muted"
			/>
		</div>
	</span>
{/snippet}

{#snippet subject()}
	<span class="flex min-w-0 items-center gap-2">
		<a href={commitHref} class="truncate text-foreground-default no-underline hover:underline">
			{commit.subject}
		</a>
		{#if commit.body}
			<button
				type="button"
				class="shrink-0 cursor-pointer rounded-sm bg-background-inset px-1 hover:bg-background-muted"
				aria-expanded={expanded}
				aria-label="Toggle commit body"
				onclick={() => (expanded = !expanded)}
			>
				<Ellipsis class="size-3" aria-hidden="true" />
			</button>
		{/if}
		{#if tagsByCommit}
			<Pending>
				{#each (await tagsByCommit)[commit.hash] ?? [] as name (name)}
					<Tag color="gray" class="shrink-0 font-mono">{name}</Tag>
				{/each}
			</Pending>
		{/if}
	</span>
{/snippet}

{#snippet pipeline()}
	{#if pipelineStatuses}
		<span class="flex min-h-9 items-center">
			<Pending>
				{@const status = (await pipelineStatuses)[commit.hash]}
				{#if status}
					<PipelineWorkflows {ownerHandle} {repoName} pipeline={status} />
				{/if}
			</Pending>
		</span>
	{/if}
{/snippet}

{#snippet when()}
	<TimeAgo value={commit.when} class="shrink-0 whitespace-nowrap text-foreground-muted" />
{/snippet}

<!--
	only the columns come from CommitRows; the rows are the row's own, so the cells
	keep a comfortable height and an expanded body drops underneath them.
-->
<div
	class="{className} px-4 md:col-span-full md:grid md:grid-cols-subgrid md:grid-rows-[minmax(3rem,auto)] md:items-center"
>
	<div class="hidden md:contents">
		{@render author()}
		<span class="flex flex-row items-center gap-2">
			{@render actions()}
			{@render sha()}
		</span>
		{@render subject()}
		<span class="flex flex-row items-center gap-2 justify-self-end">
			{@render pipeline()}
			{@render when()}
		</span>
	</div>

	<div class="flex flex-col gap-2 py-4 text-foreground-muted md:hidden">
		{@render subject()}
		<div class="flex items-center justify-between gap-2">
			{@render author()}
			<span class="flex flex-row items-center gap-2">
				{@render pipeline()}
				{@render actions()}
			</span>
		</div>
		<div class="flex items-center justify-between gap-2">
			{@render sha()}
			{@render when()}
		</div>
	</div>

	{#if commit.body && expanded}
		<p
			class="pb-2 typography-paragraph-small whitespace-pre-wrap text-foreground-muted md:col-span-full"
		>
			{commit.body}
		</p>
	{/if}
</div>
