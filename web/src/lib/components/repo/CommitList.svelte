<script lang="ts">
	import { resolve } from "$app/paths";
	import CommitBodyToggle from "#lib/components/repo/CommitBodyToggle.svelte";
	import CommitSignOff from "#lib/components/repo/CommitSignOff.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import User from "#lib/components/ui/User.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import { hasBodyBeyondSignOffs, signOffsFrom } from "#lib/api/repo.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commits: CommitSummary[];
		tagsByCommit?: Record<string, string[]>;
		pipelineStatuses?: Promise<CommitStatuses | undefined>;
	}

	let { ownerHandle, repoName, commits, tagsByCommit = {}, pipelineStatuses }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	let expanded = $state<Record<string, boolean>>({});

	const signOffsByCommit = $derived(
		Object.fromEntries(commits.map((commit) => [commit.hash, signOffsFrom(commit.body)]))
	);
</script>

<div class="flex flex-col gap-md">
	{#each commits as commit (commit.hash)}
		<div>
			<span class="space-x-1.5">
				<a
					href={resolve(`${base}/commit/${commit.hash}` as "/")}
					class="no-underline hover:underline"
				>
					{commit.subject}
				</a>
				{#if signOffsByCommit[commit.hash].length > 0}
					<CommitSignOff
						signOffs={signOffsByCommit[commit.hash]}
						class="align-middle"
						size="small"
					/>
				{/if}
				{#if hasBodyBeyondSignOffs(commit.body)}
					<CommitBodyToggle
						class="inline-flex align-middle"
						expanded={expanded[commit.hash] === true}
						onclick={() => (expanded[commit.hash] = !expanded[commit.hash])}
					/>
				{/if}
			</span>

			{#if hasBodyBeyondSignOffs(commit.body) && expanded[commit.hash]}
				<p
					class="mt-2xs pb-xs typography-paragraph-small whitespace-pre-wrap text-foreground-muted"
				>
					{commit.body}
				</p>
			{/if}

			<div
				class="mt-1.25 flex flex-wrap items-center gap-xs typography-paragraph-small text-foreground-muted"
			>
				<a
					href={resolve(`${base}/commit/${commit.hash}` as "/")}
					title={commit.changeId ? `jj change id: ${commit.changeId}` : undefined}
					class="rounded-md bg-background-inset px-xs py-3xs typography-monospace-small text-foreground-default no-underline hover:underline"
				>
					{commit.shortHash}
				</a>
				{#if commit.authorHandle}
					<User did={commit.authorDid} handle={commit.authorHandle} size="small" link />
				{:else if commit.authorName && commit.authorEmail && !commit.authorDid}
					<a
						href="mailto:{commit.authorEmail}"
						class="inline-flex items-center text-inherit hover:underline"
					>
						<User handle={commit.authorName} size="small" link={false} />
					</a>
				{:else if commit.authorName}
					<User
						did={commit.authorDid}
						handle={commit.authorName}
						size="small"
						link={false}
					/>
				{/if}
				{#if commit.when}
					<Separator variant="dot" />
					<TimeAgo value={commit.when} />
				{/if}
				{#if (tagsByCommit[commit.hash] ?? []).length > 0}
					<Separator variant="dot" />
					{#each tagsByCommit[commit.hash] as name (name)}
						<Tag color="gray" class="typography-monospace-regular">{name}</Tag>
					{/each}
				{/if}
				{#if pipelineStatuses}
					<Pending>
						{@const pipeline = (await pipelineStatuses)?.[commit.hash]}
						{#if pipeline}
							<PipelineWorkflows
								{ownerHandle}
								{repoName}
								size="mini"
								{pipeline}
								variant="symbol"
							/>
						{/if}
					</Pending>
				{/if}
			</div>
		</div>
	{/each}
</div>
