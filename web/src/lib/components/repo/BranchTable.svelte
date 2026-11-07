<script lang="ts">
	import { resolve } from "$app/paths";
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

<section id="branches-table" class="overflow-x-auto rounded-md bg-background-default px-xl py-md">
	<h2 class="mb-md typography-paragraph-regular font-bold">Branches</h2>

	{#if branches.length === 0}
		<p class="py-xl text-center text-foreground-subtle">This repository has no branches.</p>
	{:else}
		<div class="hidden divide-y divide-border-default md:flex md:flex-col">
			<div class="grid grid-cols-14 gap-md">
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
					class={clickableRow({ class: "-mx-xs grid grid-cols-14 gap-md px-xs py-sm" })}
					{@attach rowLink}
				>
					<div class="col-span-4 flex items-center gap-xs align-top">
						<RowLink href={treeHref(branch.name)} class="truncate">
							{branch.name}
						</RowLink>
						{#if branch.isDefault}
							<Tag color="inset" class="typography-monospace-regular">Default</Tag>
						{/if}
					</div>
					<div class="col-span-2 align-top typography-monospace-regular">
						{branch.hash.slice(0, 8)}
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

		<div class="md:hidden">
			{#each branches as branch, index (branch.name)}
				<div
					class={clickableRow({
						class: [
							"p-xs",
							index < branches.length - 1 && "border-b border-border-default"
						]
					})}
					{@attach rowLink}
				>
					<div class="flex items-center gap-xs">
						<RowLink href={treeHref(branch.name)} class="truncate font-medium">
							{branch.name}
						</RowLink>
						{#if branch.isDefault}
							<Tag color="inset" class="typography-monospace-regular">Default</Tag>
						{/if}
					</div>
					<div
						class="mt-2xs flex items-center gap-2xs typography-paragraph-small text-foreground-muted"
					>
						<span class="typography-monospace-regular">{branch.hash.slice(0, 8)}</span>
						{#if branch.when}
							<Separator variant="dot" />
							<TimeAgo value={branch.when} />
						{/if}
					</div>
				</div>
			{/each}
		</div>
	{/if}
</section>
