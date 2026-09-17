<script lang="ts">
	import { resolve } from "$app/paths";
	import Copy from "$icon/copy";
	import FolderCode from "$icon/folder-code";
	import CommitBodyToggle from "$lib/components/repo/CommitBodyToggle.svelte";
	import CommitSignOff from "$lib/components/repo/CommitSignOff.svelte";
	import Button, { type ButtonVariants } from "$lib/components/ui/Button.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import User from "$lib/components/ui/User.svelte";
	import { hasBodyBeyondSignOffs, signOffsFrom } from "$lib/api/repo";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import PipelineWorkflows from "$lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";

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

	const signOffs = $derived(signOffsFrom(commit.body));
	const hasBody = $derived(hasBodyBeyondSignOffs(commit.body));
</script>

{#snippet author()}
	<span class="flex min-w-0 items-center gap-1">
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

{#snippet subject(wrap = false)}
	<span class={wrap ? "min-w-0 space-x-2" : "flex min-w-0 items-center gap-2"}>
		<a
			href={commitHref}
			class="{wrap
				? 'wrap-break-word'
				: 'truncate'} text-foreground-default no-underline hover:underline"
			title={commit.subject}
		>
			{commit.subject}
		</a>
		{#if signOffs.length > 0}
			<CommitSignOff {signOffs} class={wrap ? "align-middle" : ""} />
		{/if}
		{#if hasBody}
			<CommitBodyToggle
				{expanded}
				onclick={() => (expanded = !expanded)}
				class={wrap ? "inline-flex align-middle" : ""}
			/>
		{/if}
		{#if tagsByCommit}
			<Pending>
				{#each (await tagsByCommit)[commit.hash] ?? [] as name (name)}
					<Tag color="gray" class="shrink-0 typography-monospace-regular">{name}</Tag>
				{/each}
			</Pending>
		{/if}
		{#if wrap}
			{@render pipeline("min-h-0 inline-flex align-middle", "small")}
		{/if}
	</span>
{/snippet}

{#snippet pipeline(extra = "", size: ButtonVariants["size"] = "regular")}
	{#if pipelineStatuses}
		<span class="flex min-h-9 items-center {extra}">
			<Pending>
				{@const status = (await pipelineStatuses)[commit.hash]}
				{#if status}
					<PipelineWorkflows {ownerHandle} {repoName} pipeline={status} {size} />
				{/if}
			</Pending>
		</span>
	{/if}
{/snippet}

{#snippet mobileMenu()}
	<MoreMenu label="More actions for commit {commit.shortHash}" size="small">
		<DropdownItem icon={Copy} onclick={() => navigator.clipboard.writeText(commit.hash)}>
			Copy SHA
		</DropdownItem>
		<DropdownItem icon={FolderCode} href={treeHref}>Browse repository</DropdownItem>
	</MoreMenu>
{/snippet}

{#snippet body(extra = "")}
	{#if hasBody && expanded}
		<p
			class="pb-2 typography-paragraph-small whitespace-pre-wrap text-foreground-muted {extra}"
		>
			{commit.body}
		</p>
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

	<div class="flex flex-col gap-1 py-4 text-foreground-muted md:hidden">
		<div class="flex min-w-0 items-start">
			{@render subject(true)}
			<span class="ml-auto shrink-0">{@render mobileMenu()}</span>
		</div>
		{@render body()}
		<div class="flex min-w-0 items-center gap-1">
			{@render author()}
			<span class="shrink-0">committed</span>
			{@render when()}
		</div>
	</div>

	<div class="hidden md:contents">
		{@render body("md:col-start-3")}
	</div>
</div>
