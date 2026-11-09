<script lang="ts">
	import { resolve } from "$app/paths";
	import GitBranch from "$icon/git-branch";
	import Card from "#lib/components/ui/Card.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		branches: BranchSummary[];
	}

	let { ownerHandle, repoName, branches }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const treeHref = (name: string) => resolve(`${base}/tree/${encodeURIComponent(name)}` as "/");
	const subject = (message?: string) => message?.split("\n\n")[0] ?? "";
</script>

<!-- the same card, header and rows as the commit log -->
<Card padding="none">
	<h2 class="p-md">
		<PanelHeader title="Branches" icon={GitBranch} />
	</h2>

	{#if branches.length === 0}
		<EmptyState
			size="inline"
			message="This repository has no branches."
			class="justify-center border-t border-border-default py-xl"
		/>
	{:else}
		<!-- every row subgrids into the list's columns, so names, hashes and dates line up -->
		<div
			class="divide-y divide-border-default border-t border-border-default md:grid md:grid-cols-[minmax(0,3fr)_max-content_minmax(0,7fr)_max-content] md:gap-x-xl"
		>
			{#each branches as branch (branch.name)}
				<div
					class={clickableRow({
						class: "flex flex-wrap items-center gap-x-xs gap-y-2xs p-4 md:col-span-full md:grid md:min-h-12 md:grid-cols-subgrid md:gap-x-[normal] md:py-0"
					})}
					{@attach rowLink}
				>
					<span class="flex min-w-0 items-center gap-xs max-md:basis-full">
						<RowLink href={treeHref(branch.name)} class="truncate">
							{branch.name}
						</RowLink>
						{#if branch.isDefault}
							<Tag color="inset" class="typography-monospace-regular">Default</Tag>
						{/if}
					</span>
					<span class="typography-monospace-regular max-md:text-foreground-muted">
						{branch.hash.slice(0, 8)}
					</span>
					<span class="min-w-0 truncate max-md:hidden">{subject(branch.message)}</span>
					{#if branch.when}
						<Separator variant="dot" class="text-foreground-muted md:hidden" />
						<TimeAgo
							value={branch.when}
							class="text-foreground-muted md:justify-self-end"
						/>
					{:else}
						<span class="max-md:hidden"></span>
					{/if}
				</div>
			{/each}
		</div>
	{/if}
</Card>
