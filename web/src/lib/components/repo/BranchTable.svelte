<script lang="ts">
	import { resolve } from "$app/paths";
	import Card from "#lib/components/ui/Card.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { BranchSummary } from "#lib/components/repo/types.ts";
	import GitBranch from "$icon/git-branch";

	interface Props {
		ownerHandle: string;
		repoName: string;
		branches: BranchSummary[];
	}

	let { ownerHandle, repoName, branches }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const treeHref = (name: string) => resolve(`${base}/tree/${encodeURIComponent(name)}` as "/");
	const logHref = (name: string) => resolve(`${base}/commits/${encodeURIComponent(name)}` as "/");
	const subject = (message?: string) => message?.split("\n\n")[0] ?? "";
</script>

<Card padding="none">
	{#if branches.length === 0}
		<EmptyState
			size="inline"
			message="This repository has no branches."
			class="justify-center py-xl"
		/>
	{:else}
		<h2
			class="flex flex-wrap items-center gap-xs p-md typography-paragraph-regular font-medium"
		>
			<GitBranch class="size-3.5 shrink-0" aria-hidden="true" />
			Branches
		</h2>

		<div
			class="hidden divide-y divide-border-default border-t border-border-default md:flex md:flex-col"
		>
			<div class="grid grid-cols-14 gap-md px-4">
				<div
					class="col-span-4 py-xs text-left typography-paragraph-regular font-bold text-foreground-muted"
				>
					Name
				</div>
				<div
					class="col-span-2 py-xs text-left typography-paragraph-regular font-bold text-foreground-muted"
				>
					Commit
				</div>
				<div
					class="col-span-6 py-xs text-left typography-paragraph-regular font-bold text-foreground-muted"
				>
					Message
				</div>
				<div
					class="col-span-2 justify-self-end py-xs text-left typography-paragraph-regular font-bold text-foreground-muted"
				>
					Date
				</div>
			</div>
			{#each branches as branch (branch.name)}
				<div
					class="grid min-h-12 grid-cols-14 items-center gap-md px-4 hover:bg-background-subtle"
				>
					<div class="col-span-4 flex items-center gap-xs align-top">
						<a
							href={treeHref(branch.name)}
							class="truncate text-foreground-default no-underline hover:underline"
						>
							{branch.name}
						</a>
						{#if branch.isDefault}
							<Tag color="inset" class="typography-monospace-regular">Default</Tag>
						{/if}
					</div>
					<div class="col-span-2 align-top typography-monospace-regular">
						<a href={logHref(branch.name)} class="no-underline hover:underline">
							{branch.hash.slice(0, 8)}
						</a>
					</div>
					<div class="col-span-6 align-top wrap-break-word">
						{subject(branch.message)}
					</div>
					<div class="col-span-2 justify-self-end align-top text-foreground-muted">
						{#if branch.when}
							<TimeAgo value={branch.when} />
						{/if}
					</div>
				</div>
			{/each}
		</div>

		<div class="divide-y divide-border-default border-t border-border-default md:hidden">
			{#each branches as branch (branch.name)}
				<div class="p-4 hover:bg-background-subtle">
					<div class="flex items-center gap-xs">
						<a
							href={treeHref(branch.name)}
							class="truncate font-medium text-foreground-default no-underline hover:underline"
						>
							{branch.name}
						</a>
						{#if branch.isDefault}
							<Tag color="inset" class="typography-monospace-regular">Default</Tag>
						{/if}
					</div>
					<div
						class="mt-2xs flex items-center gap-2xs typography-paragraph-small text-foreground-muted"
					>
						<a
							href={logHref(branch.name)}
							class="typography-monospace-regular no-underline hover:underline"
						>
							{branch.hash.slice(0, 8)}
						</a>
						{#if branch.when}
							<Separator variant="dot" />
							<TimeAgo value={branch.when} />
						{/if}
					</div>
				</div>
			{/each}
		</div>
	{/if}
</Card>
