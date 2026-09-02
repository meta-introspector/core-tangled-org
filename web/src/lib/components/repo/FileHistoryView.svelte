<script lang="ts">
	import History from "$icon/history";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Pagination from "$lib/components/ui/Pagination.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import CommitRows from "$lib/components/repo/CommitRows.svelte";
	import CommitRow from "$lib/components/repo/CommitRow.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";
	import { baseName, blobHref } from "$lib/components/repo/urls";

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

	const fileName = $derived(baseName(path));
	const parentPath = $derived(path.slice(0, path.length - fileName.length));
</script>

<TabPanel padded={false} class="pb-6">
	<h2
		class="flex flex-wrap items-center gap-2 p-4 pb-8 typography-paragraph-regular font-medium md:pb-4"
	>
		<History class="size-4 shrink-0" aria-hidden="true" />
		Version history of
		<a
			href={blobHref(ownerHandle, repoName, ref, path)}
			title={path}
			aria-label={path}
			class="flex min-w-0 rounded-sm bg-background-inset px-1 typography-monospace-regular text-foreground-default no-underline hover:underline"
			>{#if parentPath}<span class="truncate">{parentPath}</span>{/if}<span class="shrink-0"
				>{fileName}</span
			></a
		>
	</h2>

	{#if commits.length === 0}
		<EmptyState
			size="inline"
			message="No commits touch this file at {ref}."
			class="justify-center px-4 pb-8"
		/>
	{:else}
		<div class="flex flex-col gap-8 md:gap-6">
			{#each groups as group (group.commits[0].hash)}
				<div class="flex flex-col">
					<h3 class="px-4 pb-1 typography-paragraph-regular text-foreground-muted">
						{group.label}
					</h3>
					<CommitRows
						class="mt-2 divide-y divide-border-default border-y border-border-default"
					>
						{#each group.commits as commit (commit.hash)}
							<CommitRow {ownerHandle} {repoName} {commit} />
						{/each}
					</CommitRows>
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
