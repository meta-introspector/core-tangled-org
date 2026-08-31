<script lang="ts">
	import { resolve } from "$app/paths";
	import Ellipsis from "$icon/ellipsis";
	import FolderCode from "$icon/folder-code";
	import History from "$icon/history";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Pagination from "$lib/components/ui/Pagination.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import User from "$lib/components/ui/User.svelte";
	import type { CommitSummary } from "./types";
	import { baseName, blobHref } from "./urls";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ref: string;
		path: string;
		commits: CommitSummary[];
		page: number;
		pageCount: number;
		onPageChange?: (page: number) => void;
	}

	let { ownerHandle, repoName, ref, path, commits, page, pageCount, onPageChange }: Props =
		$props();

	const base = $derived(`/${ownerHandle}/${repoName}`);

	const month = new Intl.DateTimeFormat("en", { month: "long", year: "numeric" });
	const monthOf = (when: string): string => {
		const date = new Date(when);
		return Number.isNaN(date.getTime()) ? "Undated" : month.format(date);
	};

	// the log comes back newest first, so a run of same-month commits is
	// contiguous and one pass is enough to cut the groups
	const groups = $derived.by(() => {
		const cut: { label: string; commits: CommitSummary[] }[] = [];
		for (const commit of commits) {
			const label = monthOf(commit.when);
			const open = cut.at(-1);
			if (open?.label === label) open.commits.push(commit);
			else cut.push({ label, commits: [commit] });
		}
		return cut;
	});

	let expanded = $state<Record<string, boolean>>({});

	const fileName = $derived(baseName(path));
	const parentPath = $derived(path.slice(0, path.length - fileName.length));
</script>

{#snippet author(commit: CommitSummary)}
	<span class="flex min-w-0 items-center gap-1">
		{#if commit.authorHandle}
			<User did={commit.authorDid} handle={commit.authorHandle} size="small" link />
		{:else if commit.authorName && commit.authorEmail && !commit.authorDid}
			<Avatar size="large" />
			<a href="mailto:{commit.authorEmail}" class="truncate no-underline hover:underline">
				{commit.authorName}
			</a>
		{:else}
			<Avatar size="large" />
			<span class="truncate">{commit.authorName}</span>
		{/if}
	</span>
{/snippet}

{#snippet info(commit: CommitSummary)}
	<span class="flex items-center gap-2">
		<a
			href={resolve(`${base}/commit/${commit.hash}` as "/")}
			title={commit.changeId ? `jj change id: ${commit.changeId}` : undefined}
			class="rounded-sm bg-background-inset px-1 typography-monospace-small text-foreground-default no-underline hover:underline"
		>
			{commit.shortHash}
		</a>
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
				href={resolve(`${base}/tree/${commit.hash}` as "/")}
				title="Browse repository at this commit"
				aria-label="Browse repository at this commit"
				icon={FolderCode}
				class="fill-foreground-muted stroke-foreground-muted text-foreground-muted"
			/>
		</div>
	</span>
{/snippet}

{#snippet subject(commit: CommitSummary)}
	<span class="flex min-w-0 items-center gap-2">
		<a
			href={resolve(`${base}/commit/${commit.hash}` as "/")}
			class="truncate text-foreground-default no-underline hover:underline"
		>
			{commit.subject}
		</a>
		{#if commit.body}
			<button
				type="button"
				class="shrink-0 cursor-pointer rounded-sm bg-background-inset px-1 hover:bg-background-muted"
				aria-expanded={expanded[commit.hash] === true}
				aria-label="Toggle commit body"
				onclick={() => (expanded[commit.hash] = !expanded[commit.hash])}
			>
				<Ellipsis class="size-3" aria-hidden="true" />
			</button>
		{/if}
	</span>
{/snippet}

{#snippet when(commit: CommitSummary)}
	<TimeAgo value={commit.when} class="shrink-0 whitespace-nowrap text-foreground-muted" />
{/snippet}

{#snippet row(commit: CommitSummary)}
	<div class="px-4">
		<div
			class="hidden md:grid md:min-h-12 md:grid-cols-[minmax(0,2fr)_max-content_minmax(0,5fr)_max-content] md:items-center md:gap-x-6"
		>
			{@render author(commit)}
			{@render info(commit)}
			{@render subject(commit)}
			<span class="justify-self-end">{@render when(commit)}</span>
		</div>

		<div class="flex flex-col gap-1 py-2 md:hidden">
			{@render subject(commit)}
			<div class="flex flex-wrap items-center gap-2 text-foreground-muted">
				{@render author(commit)}
				{@render info(commit)}
				{@render when(commit)}
			</div>
		</div>

		{#if commit.body && expanded[commit.hash]}
			<p class="pb-2 typography-paragraph-small whitespace-pre-wrap text-foreground-muted">
				{commit.body}
			</p>
		{/if}
	</div>
{/snippet}

<TabPanel padded={false} class="pb-6">
	<h2 class="flex flex-wrap items-center gap-2 p-4 typography-paragraph-regular font-medium">
		<History class="size-4 shrink-0" aria-hidden="true" />
		Version history of
		<a
			href={blobHref(ownerHandle, repoName, ref, path)}
			title={path}
			aria-label={path}
			class="flex min-w-0 rounded-sm bg-background-inset px-1 typography-monospace-regular font-normal text-foreground-default no-underline hover:underline"
			>{#if parentPath}<span class="truncate text-foreground-muted">{parentPath}</span
				>{/if}<span class="shrink-0">{fileName}</span></a
		>
	</h2>

	{#if commits.length === 0}
		<p class="px-4 pb-8 text-center text-foreground-muted">
			No commits touch this file at {ref}.
		</p>
	{:else}
		<div class="flex flex-col gap-6">
			{#each groups as group (group.commits[0].hash)}
				<div class="flex flex-col">
					<h3 class="px-4 pb-1 typography-paragraph-regular text-foreground-muted">
						{group.label}
					</h3>
					<div class="mt-2 divide-y divide-border-default border-y border-border-default">
						{#each group.commits as commit (commit.hash)}
							{@render row(commit)}
						{/each}
					</div>
				</div>
			{/each}
		</div>
	{/if}
</TabPanel>

{#if pageCount > 1}
	<div class="mt-4 flex justify-center">
		<Pagination {page} total={pageCount} labels onchange={onPageChange} class="gap-5" />
	</div>
{/if}
