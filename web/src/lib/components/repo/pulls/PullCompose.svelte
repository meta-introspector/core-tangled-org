<script lang="ts">
	import { untrack } from "svelte";
	import { goto } from "$app/navigation";
	import { routePath } from "$lib/routes";
	import { now as tidNow } from "@atcute/tid";
	import ArrowLeftRight from "$icon/arrow-left-right";
	import Copy from "$icon/copy";
	import CopyCheck from "$icon/copy-check";
	import FolderCode from "$icon/folder-code";
	import GitCommitVertical from "$icon/git-commit-vertical";
	import GitPullRequestCreate from "$icon/git-pull-request-create";
	import TriangleAlert from "$icon/triangle-alert";
	import { createBobbinClient } from "$lib/api/client";
	import { getBranch, getMergeBase } from "$lib/api/knotmirror";
	import { keepCommit, putPull } from "$lib/api/pull";
	import { composeQuery, type PullSource } from "$lib/api/pullCompose";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import MarkdownEditor from "$lib/components/ui/MarkdownEditor.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import type { PullRecord } from "$lib/api/records";
	import type { BranchEntry, BranchSummary, CommitSummary } from "$lib/api/repo";
	import type { SelectOption } from "$lib/components/ui/selectField";
	import type { MarkupContext } from "$lib/markup";
	import type { ForkOption } from "../../../../routes/[handle]/[repo]/pulls/new/+page";
	import { formatCount } from "$lib/format";

	/** everything the route's load function derived, passed through in full */
	interface Compose {
		branches: BranchSummary[];
		sourceBranches: BranchEntry[];
		forkBranches: BranchEntry[];
		forks: ForkOption[];
		source: PullSource;
		sourceBranch: string;
		targetBranch: string;
		fork: string;
		patch: string;
		sourceRepoDid: string;
		sourceKnot: string;
		showDetails: boolean;
		prefillError: string;
		commits: CommitSummary[];
		commitsError: string;
		/** `owner/repo` of the source repo, for the browse-at-commit links */
		sourceRepoPath: string;
	}

	interface Props {
		ownerHandle: string;
		repoName: string;
		repoDid: string;
		knotMirrorUrl: string;
		markup: MarkupContext;
		compose: Compose;
	}

	let { ownerHandle, repoName, repoDid, knotMirrorUrl, markup, compose }: Props = $props();

	const auth = getAuth();
	const base = $derived(`/${ownerHandle}/${repoName}/pulls`);

	let title = $state("");
	let body = $state("");
	// there is no support for patch mode yet
	let patch = $state(untrack(() => compose.patch));

	// select components change the url, and the load function runs again
	const navigate = (
		change: Partial<Pick<Compose, "source" | "sourceBranch" | "targetBranch" | "fork">>
	) => {
		const next = {
			source: compose.source,
			sourceBranch: compose.sourceBranch,
			targetBranch: compose.targetBranch,
			fork: compose.fork,
			...change
		};
		// a mode change removes the other mode's branch pick. this pick no longer
		// names anything in the new candidate list
		if (change.source && change.source !== compose.source) next.sourceBranch = "";
		if (change.fork && change.fork !== compose.fork) next.sourceBranch = "";
		const query = composeQuery(next);
		void goto(routePath(`${base}/new${query ? `?${query}` : ""}`), {
			replaceState: true,
			noScroll: true,
			keepFocus: true
		});
	};

	const defaultHint = (branch: BranchEntry) => (branch.is_default ? "default" : undefined);

	const targetOptions = $derived(
		compose.branches.map((branch): SelectOption => {
			// the source branch cannot be the target too, because that compares a branch with itself
			const isSource =
				compose.source === "branch" &&
				Boolean(compose.sourceBranch) &&
				branch.name === compose.sourceBranch;
			return {
				value: branch.name,
				hint: isSource ? "source" : branch.isDefault ? "default" : undefined,
				disabled: isSource
			};
		})
	);

	const branchOptions = $derived(
		compose.sourceBranches.map((branch, index): SelectOption => {
			const isTarget =
				Boolean(compose.targetBranch) && branch.reference.name === compose.targetBranch;
			return {
				value: branch.reference.name,
				// because the list is sorted by recency, the first item is the newest branch
				hint: isTarget ? "target" : index === 0 ? "new" : defaultHint(branch),
				disabled: isTarget
			};
		})
	);

	const forkBranchOptions = $derived(
		compose.forkBranches.map((branch, index): SelectOption => ({
			value: branch.reference.name,
			hint: index === 0 ? "new" : defaultHint(branch)
		}))
	);

	// every branch picker uses this same object. this keeps the copy the same across all of them
	const branchSearch = {
		rich: true,
		searchPlaceholder: "Find a branch…",
		emptyLabel: "No branch matches"
	};

	const forkOptions = $derived(
		compose.forks.map((fork): SelectOption => ({
			value: fork.repoDid,
			label: `${ownerHandle}/${fork.name}`
		}))
	);

	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const agent = auth.agent;
		if (!agent) throw new Error("You must be signed in to open a pull request.");

		if (title.trim() === "") throw new Error("Title is required");
		if (!compose.targetBranch) throw new Error("Target branch is required.");
		if (compose.source === "patch") throw new Error("Patch based PR is currently unsupported.");
		if (!compose.sourceBranch) throw new Error("Neither source branch nor patch supplied.");
		if (compose.sourceRepoDid === repoDid && compose.sourceBranch === compose.targetBranch) {
			throw new Error("Source and target branch must be different.");
		}
		if (!knotMirrorUrl) {
			throw new Error("No knot mirror is configured, so branch refs can't be resolved.");
		}

		// keepCommit pins against the record's at-uri. because of this, the code mints the rkey first
		const rkey = tidNow();
		const uri = `at://${agent.sub}/sh.tangled.repo.pull/${rkey}`;
		const mirror = createBobbinClient({ serviceUrl: knotMirrorUrl, fetch: globalThis.fetch });

		const [mergeBase, head] = await Promise.all([
			getMergeBase(mirror, {
				repo: compose.sourceRepoDid,
				base: compose.targetBranch,
				head: compose.sourceBranch
			}),
			getBranch(mirror, { repo: compose.sourceRepoDid, name: compose.sourceBranch })
		]);

		// the code pins the commit before the record is written, because gc can remove the head in between
		console.log("keepCommit", {
			repo: compose.sourceRepoDid,
			oid: head.hash,
			record: uri
		});
		await keepCommit(agent, compose.sourceKnot, {
			repo: compose.sourceRepoDid,
			oid: head.hash,
			record: uri
		});

		const createdAt = new Date().toISOString();
		const record: PullRecord = {
			$type: "sh.tangled.repo.pull",
			title,
			body,
			// SAFETY: repoDid is the repo record's own did, and the branch comes off its ref list.
			target: { repo: repoDid, branch: compose.targetBranch } as PullRecord["target"],
			// SAFETY: the source repo did and branch come off the fork the user picked.
			source: {
				repo: compose.sourceRepoDid,
				branch: compose.sourceBranch
			} as PullRecord["source"],
			rounds: [],
			versions: [{ base: mergeBase.commit, head: head.hash, createdAt }],
			// SAFETY: createdAt is an ISO string, the format the lexicon brands.
			createdAt: createdAt as PullRecord["createdAt"]
		};
		await putPull(agent, rkey, record);

		await goto(routePath(base));
	});

	const canSubmit = $derived(title.trim() !== "" && !save.loading);

	// the hash of the row where the copy button last fired. this lets that row's icon flip
	let copied = $state("");
	const copySha = async (hash: string) => {
		await navigator.clipboard.writeText(hash);
		copied = hash;
		setTimeout(() => (copied = copied === hash ? "" : copied), 1500);
	};

	const PATCH_PLACEHOLDER = [
		"diff --git a/file.txt b/file.txt",
		"index 1234567..abcdefg 100644",
		"--- a/file.txt",
		"+++ b/file.txt"
	].join("\n");

	const tabBase =
		"group flex flex-1 flex-col gap-1 rounded-sm p-3 text-left transition-colors disabled:cursor-not-allowed";
	const tabActive = "cursor-default border border-border-default bg-background-default shadow-xs";
	const tabIdle = "border border-transparent hover:bg-background-default/60";
	const connector = "absolute top-3 -bottom-6 left-3 w-px -translate-x-1/2 bg-border-default";
</script>

{#snippet stepNumber(n: number)}
	<span
		class="inline-flex size-6 items-center justify-center rounded-full bg-background-emphasis typography-paragraph-small font-bold text-foreground-subtle"
		>{n}</span
	>
{/snippet}

{#snippet notice(message: string, danger = false)}
	<div
		class="rounded-sm border px-4 py-3 typography-paragraph-small {danger
			? 'border-border-danger bg-background-danger-subtle text-foreground-danger'
			: 'border-border-default bg-background-subtle text-foreground-muted'}"
	>
		{message}
	</div>
{/snippet}

{#snippet tab(mode: PullSource, heading: string, description: string, disabled = false)}
	<button
		type="button"
		{disabled}
		class="{tabBase} {compose.source === mode ? tabActive : tabIdle}"
		onclick={() => compose.source !== mode && navigate({ source: mode })}
	>
		<span class="typography-paragraph-small font-medium text-foreground-default">{heading}</span
		>
		<span class="typography-paragraph-small text-foreground-muted">{description}</span>
	</button>
{/snippet}

<div class="flex flex-col">
	{#if compose.prefillError}
		<div
			class="mb-4 flex items-center gap-2 rounded-sm border border-border-danger bg-background-danger-subtle px-3 py-2 typography-paragraph-small text-foreground-danger"
		>
			<TriangleAlert class="size-4 shrink-0" aria-hidden="true" />
			<span>{compose.prefillError}</span>
		</div>
	{/if}

	<form onsubmit={save.run} class="flex flex-col gap-6">
		<section class="relative flex flex-col gap-3">
			<div class={connector}></div>
			<div class="relative flex items-center gap-4">
				<div class="relative z-10 shrink-0">{@render stepNumber(1)}</div>
				<h3
					class="my-0 typography-paragraph-small font-bold tracking-wide text-foreground-default"
				>
					Source
				</h3>
			</div>
			<div class="ml-10 flex flex-col gap-3">
				<div
					class="flex items-center justify-stretch gap-1 rounded-md border border-border-default bg-background-subtle p-1.5"
				>
					{@render tab("branch", "Compare branches", "Select a source branch")}
					{@render tab("fork", "Compare forks", "Select a fork and branch as the source")}
					{@render tab(
						"patch",
						"Paste patch",
						"Paste a git diff or git format-patch",
						true
					)}
				</div>

				{#if compose.source === "patch"}
					<Field label="Merge into" class="max-w-xs">
						{#snippet children({ id })}
							<Select
								{id}
								{...branchSearch}
								label="Merge into"
								options={targetOptions}
								value={compose.targetBranch}
								placeholder={compose.targetBranch ? undefined : "Target branch"}
								onSelect={(value) => navigate({ targetBranch: value })}
							/>
						{/snippet}
					</Field>
					<div class="flex flex-col gap-2">
						<p class="my-0 typography-paragraph-small text-foreground-muted">
							You can paste a <code>git diff</code> or a <code>git format-patch</code> patch
							series here.
						</p>
						<Textarea
							rows={12}
							bind:value={patch}
							class="resize-y font-mono"
							placeholder={PATCH_PLACEHOLDER}
						/>
					</div>
				{:else}
					<div class="flex flex-col gap-3 md:flex-row md:flex-wrap">
						<Field label="Merge into" class="min-w-48">
							{#snippet children({ id })}
								<Select
									{id}
									{...branchSearch}
									label="Merge into"
									options={targetOptions}
									value={compose.targetBranch}
									placeholder={compose.targetBranch ? undefined : "Target branch"}
									onSelect={(value) => navigate({ targetBranch: value })}
								/>
							{/snippet}
						</Field>

						{#if compose.source === "fork"}
							<Field label="Pull from" class="min-w-48">
								{#snippet children({ id })}
									<Select
										{id}
										options={forkOptions}
										value={compose.fork}
										placeholder={compose.fork ? undefined : "Select a fork"}
										onSelect={(value) => navigate({ fork: value })}
									/>
								{/snippet}
							</Field>
							{#if compose.fork && compose.forkBranches.length > 0}
								<Field label="Branch" class="min-w-48">
									{#snippet children({ id })}
										<Select
											{id}
											{...branchSearch}
											label="Branch"
											options={forkBranchOptions}
											value={compose.sourceBranch}
											placeholder={compose.sourceBranch
												? undefined
												: "Source branch"}
											onSelect={(value) => navigate({ sourceBranch: value })}
										/>
									{/snippet}
								</Field>
							{:else}
								<p
									class="self-end typography-paragraph-small text-foreground-muted"
								>
									Select a fork first to view available branches
								</p>
							{/if}
						{:else}
							<Field label="Pull from" class="min-w-48">
								{#snippet children({ id })}
									<Select
										{id}
										{...branchSearch}
										label="Pull from"
										options={branchOptions}
										value={compose.sourceBranch}
										placeholder={compose.sourceBranch
											? undefined
											: "Source branch"}
										onSelect={(value) => navigate({ sourceBranch: value })}
									/>
								{/snippet}
							</Field>
						{/if}
					</div>
				{/if}
			</div>
		</section>

		<section class="relative flex flex-col gap-3">
			<div class="{connector} -top-6"></div>
			<div class="relative flex items-center gap-4">
				<div class="relative z-10 shrink-0">{@render stepNumber(2)}</div>
				<h3
					class="my-0 typography-paragraph-small font-bold tracking-wide text-foreground-default"
				>
					Review
				</h3>
			</div>
			<div class="ml-10 flex flex-col gap-3">
				{#if !compose.showDetails}
					{@render notice(
						compose.source === "patch"
							? "Paste a patch above to see a comparison."
							: "Pick a source and target above to see a comparison."
					)}
				{:else if compose.source === "patch"}
					<!-- TODO: add support for patch based PR -->
				{:else if compose.commitsError}
					{@render notice(compose.commitsError, true)}
				{:else if compose.commits.length === 0}
					{@render notice(
						compose.sourceBranch === compose.targetBranch
							? "Source and target are the same branch, nothing to merge."
							: "No commits between target and source. Make sure your source branch has commits not on the target."
					)}
				{:else}
					<div
						class="flex min-w-0 items-center justify-between gap-3 typography-paragraph-small text-foreground-muted"
					>
						<span class="shrink-0">
							{formatCount(compose.commits.length)}
							{compose.commits.length === 1 ? "commit" : "commits"}
						</span>
						<span
							class="inline-flex items-center gap-2 truncate typography-monospace-small text-foreground-subtle"
						>
							<span>{compose.targetBranch}</span>
							<ArrowLeftRight class="size-4 shrink-0" aria-hidden="true" />
							<span>{compose.sourceBranch}</span>
						</span>
					</div>
					<ul class="m-0 flex list-none flex-col gap-2 p-0">
						{#each compose.commits as commit (commit.hash)}
							<li
								class="flex items-center gap-3 rounded-sm border border-border-default bg-background-default px-3 py-2"
							>
								<GitCommitVertical
									class="size-4 shrink-0 text-foreground-subtle"
									aria-hidden="true"
								/>
								<span class="min-w-0 flex-1 truncate typography-paragraph-small">
									{commit.subject}
								</span>
								<span
									class="flex shrink-0 items-center gap-2 typography-paragraph-small text-foreground-muted"
								>
									{#if commit.when}<TimeAgo value={commit.when} />{/if}
									<code
										class="rounded-sm bg-background-inset px-2 py-0.5 typography-monospace-small"
									>
										{commit.shortHash}
									</code>
								</span>
								<span class="-my-2 w-px self-stretch bg-border-default"></span>
								<span class="flex shrink-0 items-center gap-1">
									<button
										type="button"
										class="cursor-pointer rounded-sm p-1 text-foreground-subtle hover:bg-background-muted"
										title="Copy SHA"
										onclick={() => copySha(commit.hash)}
									>
										{#if copied === commit.hash}
											<CopyCheck class="size-4" aria-hidden="true" />
										{:else}
											<Copy class="size-4" aria-hidden="true" />
										{/if}
									</button>
									<a
										href={routePath(
											`/${compose.sourceRepoPath}/tree/${commit.hash}`
										)}
										class="rounded-sm p-1 text-foreground-subtle hover:bg-background-muted"
										title="Browse repository at this commit"
									>
										<FolderCode class="size-4" aria-hidden="true" />
									</a>
								</span>
							</li>
						{/each}
					</ul>
					<div
						class="rounded-sm border border-border-default bg-background-subtle px-4 py-6 text-center typography-paragraph-small text-foreground-muted"
					>
						Diff preview (TODO)
					</div>
				{/if}
			</div>
		</section>

		{#if compose.showDetails}
			<section class="relative flex flex-col gap-3">
				<div
					class="{connector} -top-6 -bottom-12 mask-[linear-gradient(to_bottom,black_calc(100%-1.5rem),transparent)]"
				></div>
				<div class="relative flex items-center gap-4">
					<div class="relative z-10 shrink-0">{@render stepNumber(3)}</div>
					<h3
						class="my-0 typography-paragraph-small font-bold tracking-wide text-foreground-default"
					>
						Details
					</h3>
				</div>
				<div class="ml-10 flex flex-col gap-4">
					<Field label="Title" required>
						{#snippet children({ id })}
							<Input
								{id}
								name="title"
								required
								bind:value={title}
								disabled={save.loading}
								placeholder="One-line summary of your change."
							/>
						{/snippet}
					</Field>

					<Field label="Body">
						{#snippet children({ id })}
							<MarkdownEditor
								{id}
								name="body"
								rows={6}
								placeholder="Describe your change. Markdown is supported."
								{markup}
								bind:value={body}
								disabled={save.loading}
							/>
						{/snippet}
					</Field>

					<ErrorAlert label={save.error} />

					<div class="flex items-center justify-end">
						<Button
							type="submit"
							variant="primary"
							icon={save.loading ? Spinner : GitPullRequestCreate}
							disabled={!canSubmit}
						>
							Create pull request
						</Button>
					</div>
				</div>
			</section>
		{/if}
	</form>
</div>
