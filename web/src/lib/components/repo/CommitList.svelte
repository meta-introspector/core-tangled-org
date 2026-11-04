<script lang="ts">
	import { resolve } from "$app/paths";
	import CommitAuthor from "#lib/components/repo/CommitAuthor.svelte";
	import CommitShaButton from "#lib/components/repo/CommitShaButton.svelte";
	import CommitSubject from "#lib/components/repo/CommitSubject.svelte";
	import CommitSignature from "#lib/components/repo/CommitSignature.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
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

	const changeIds = $derived(commits.flatMap(({ changeId }) => (changeId ? [changeId] : [])));

	const signOffsByCommit = $derived(
		Object.fromEntries(commits.map((commit) => [commit.hash, signOffsFrom(commit.body)]))
	);
</script>

<div class="flex flex-col gap-sm">
	{#each commits as commit (commit.hash)}
		<div class="px-1.5">
			<CommitSubject
				href={resolve(`${base}/commit/${commit.hash}` as "/")}
				subject={commit.subject}
				hasBody={hasBodyBeyondSignOffs(commit.body)}
				expanded={expanded[commit.hash] === true}
				ontoggle={() => (expanded[commit.hash] = !expanded[commit.hash])}
			/>

			{#if hasBodyBeyondSignOffs(commit.body) && expanded[commit.hash]}
				<p
					class="relative mt-xs typography-paragraph-small wrap-anywhere whitespace-pre-wrap text-foreground-muted"
				>
					{commit.body}
				</p>
			{/if}

			<div
				class="mt-1.25 flex flex-wrap items-center gap-xs typography-paragraph-small text-foreground-muted"
			>
				{#if commit.authorHandle || commit.authorName}
					<CommitAuthor
						name={commit.authorName}
						email={commit.authorEmail}
						did={commit.authorDid}
						handle={commit.authorHandle}
						size="small"
						class="relative"
					/>
				{/if}
				{#if commit.when}
					<Separator variant="dot" />
					<TimeAgo value={commit.when} />
				{/if}
				{#if (tagsByCommit[commit.hash] ?? []).length > 0}
					<Separator variant="dot" />
					{#each tagsByCommit[commit.hash] as name (name)}
						<Tag
							color="inset"
							class="typography-monospace-regular"
							truncate
							title={name}>{name}</Tag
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
					<CommitSignature
						fingerprint={commit.signature === "verified"
							? commit.signatureFingerprint
							: undefined}
						committerDid={commit.committerDid}
						committerHandle={commit.committerHandle}
						signOffs={signOffsByCommit[commit.hash]}
					/>
					<CommitShaButton
						hash={commit.hash}
						shortHash={commit.shortHash}
						changeId={commit.changeId}
						{changeIds}
					/>
				</div>
			</div>
		</div>
	{/each}
</div>
