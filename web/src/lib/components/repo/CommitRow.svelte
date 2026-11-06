<script lang="ts">
	import { resolve } from "$app/paths";
	import FolderCode from "$icon/folder-code";
	import CommitAuthor from "#lib/components/repo/CommitAuthor.svelte";
	import CommitBodyToggle from "#lib/components/repo/CommitBodyToggle.svelte";
	import CommitCard from "#lib/components/repo/CommitCard.svelte";
	import CommitShaButton from "#lib/components/repo/CommitShaButton.svelte";
	import { verifiedSignature } from "#lib/components/repo/commitSignature.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import { tv } from "tailwind-variants";

	const row = tv({
		base: "relative hidden items-center px-4 hover:bg-background-subtle md:col-span-full md:grid md:grid-cols-subgrid md:grid-rows-[minmax(3rem,auto)]"
	});

	interface Props {
		ownerHandle: string;
		repoName: string;
		commit: CommitSummary;
		changeIds?: string[];
		tagsByCommit?: Record<string, string[]> | Promise<Record<string, string[]>>;
		pipelineStatuses?: Promise<CommitStatuses>;
		hasCi?: boolean;
		class?: string;
	}

	let {
		ownerHandle,
		repoName,
		commit,
		changeIds,
		tagsByCommit,
		pipelineStatuses,
		hasCi = false,
		class: className
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const commitHref = $derived(resolve(`${base}/commit/${commit.hash}` as "/"));
	const treeHref = $derived(resolve(`${base}/tree/${commit.hash}` as "/"));

	let expanded = $state(false);
	const hasBody = $derived(commit.body.trim() !== "");
</script>

<CommitCard
	{ownerHandle}
	{repoName}
	{commit}
	{changeIds}
	{tagsByCommit}
	{pipelineStatuses}
	class="md:hidden"
/>

<!--
	only the columns come from CommitRows; the rows are the row's own, so the cells
	keep a comfortable height and an expanded body drops underneath them.
-->
<div class={row({ class: className })}>
	<span class="relative z-1 col-start-1 row-start-1 flex min-h-7 min-w-0 items-center gap-xs">
		<CommitAuthor
			name={commit.authorName}
			email={commit.authorEmail}
			did={commit.authorDid}
			handle={commit.authorHandle}
		/>
	</span>
	<span class="relative z-1 col-start-2 row-start-1 flex items-center justify-between gap-xs">
		<Button
			variant="ghost"
			size="small"
			href={treeHref}
			title="Browse repository at this commit"
			aria-label="Browse repository at this commit"
			icon={FolderCode}
			class="fill-foreground-muted stroke-foreground-muted text-foreground-muted"
		/>
		<CommitShaButton
			hash={commit.hash}
			shortHash={commit.shortHash}
			changeId={commit.changeId}
			{changeIds}
			signature={verifiedSignature(commit)}
		/>
	</span>
	<span class="col-start-3 row-start-1 flex min-w-0 items-center gap-xs">
		<a
			href={commitHref}
			class="truncate text-foreground-default no-underline after:absolute after:inset-0 hover:no-underline"
			title={commit.subject}>{commit.subject}</a
		>
		{#if hasBody}
			<CommitBodyToggle
				{expanded}
				onclick={() => (expanded = !expanded)}
				class="relative z-1 shrink-0"
			/>
		{/if}
		{#if tagsByCommit}
			<Pending>
				{#each (await tagsByCommit)[commit.hash] ?? [] as name (name)}
					<Tag
						color="inset"
						class="max-w-40 shrink-0 typography-monospace-regular font-normal"
						truncate
						title={name}>{name}</Tag
					>
				{/each}
			</Pending>
		{/if}
	</span>
	<span class="col-start-4 row-start-1 flex items-center gap-xs justify-self-end">
		{#if pipelineStatuses}
			<span
				class={["relative z-1 flex min-h-9 items-center", hasCi && "min-w-24 justify-end"]}
			>
				<Pending>
					{@const status = (await pipelineStatuses)[commit.hash]}
					{#if status}
						<PipelineWorkflows
							{ownerHandle}
							{repoName}
							pipeline={status}
							size="regular"
						/>
					{/if}
				</Pending>
			</span>
		{/if}
		<TimeAgo
			value={commit.when}
			class="relative z-1 shrink-0 whitespace-nowrap text-foreground-muted"
		/>
	</span>
	{#if hasBody && expanded}
		<p
			class="relative z-1 col-start-3 row-start-2 pb-xs typography-paragraph-small wrap-anywhere whitespace-pre-wrap text-foreground-muted"
		>
			{commit.body}
		</p>
	{/if}
</div>
