<script lang="ts">
	import { resolve } from "$app/paths";
	import CommitSignOff from "#lib/components/repo/CommitSignOff.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import User from "#lib/components/ui/User.svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import { hasBodyBeyondSignOffs, signOffsFrom } from "#lib/api/repo.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import SquareText from "$icon/square-text";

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

<div class="flex flex-col gap-2xs">
	{#each commits as commit (commit.hash)}
		<div class="group relative rounded-md px-1.5 py-xs hover:bg-background-subtle">
			<span class="space-x-1.5">
				<a
					href={resolve(`${base}/commit/${commit.hash}` as "/")}
					class="wrap-break-word text-foreground-default no-underline after:absolute after:inset-0 hover:no-underline"
				>
					{commit.subject}
				</a>
				{#if signOffsByCommit[commit.hash].length > 0}
					<CommitSignOff
						signOffs={signOffsByCommit[commit.hash]}
						class="relative align-middle"
						size="small"
					/>
				{/if}
			</span>

			<div
				class="mt-1.25 flex flex-wrap items-center gap-xs typography-paragraph-small text-foreground-muted group-hover:text-foreground-default"
			>
				{#if commit.authorHandle && commit.authorDid}
					<ProfilePopover identifier={commit.authorDid} class="relative">
						<User
							did={commit.authorDid}
							handle={commit.authorHandle}
							size="small"
							link
						/>
					</ProfilePopover>
				{:else if commit.authorHandle}
					<User
						did={commit.authorDid}
						handle={commit.authorHandle}
						size="small"
						link
						class="relative"
					/>
				{:else if commit.authorName && commit.authorEmail && !commit.authorDid}
					<a
						href="mailto:{commit.authorEmail}"
						class="relative inline-flex items-center text-inherit hover:underline"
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
						<Tag color="gray" class="typography-monospace-regular" truncate title={name}
							>{name}</Tag
						>
					{/each}
				{/if}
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
					{#if hasBodyBeyondSignOffs(commit.body)}
						{@const toggleLabel = expanded[commit.hash]
							? "Hide description"
							: "Show description"}
						<Tooltip content={toggleLabel}>
							<Button
								variant="ghost"
								size="mini"
								icon={SquareText}
								aria-label={toggleLabel}
								aria-expanded={expanded[commit.hash] === true}
								onclick={() => (expanded[commit.hash] = !expanded[commit.hash])}
							/>
						</Tooltip>
					{/if}
					<a
						href={resolve(`${base}/commit/${commit.hash}` as "/")}
						title={commit.changeId ? `jj change id: ${commit.changeId}` : undefined}
						class="rounded-md bg-background-inset px-xs py-3xs typography-monospace-small text-foreground-default no-underline hover:underline"
					>
						{commit.shortHash}
					</a>
				</div>
			</div>

			{#if hasBodyBeyondSignOffs(commit.body) && expanded[commit.hash]}
				<p
					class="relative mt-xs typography-paragraph-small wrap-anywhere whitespace-pre-wrap text-foreground-muted"
				>
					{commit.body}
				</p>
			{/if}
		</div>
	{/each}
</div>
