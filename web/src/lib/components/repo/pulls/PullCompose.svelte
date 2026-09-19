<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const composeTab = tv({
		base: "group flex flex-1 flex-col gap-2xs rounded-sm p-sm text-left transition-colors disabled:cursor-not-allowed",
		variants: {
			active: {
				true: "cursor-default border border-border-default bg-background-default",
				false: "border border-transparent hover:bg-background-default/60"
			}
		}
	});
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { SvelteURLSearchParams } from "svelte/reactivity";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { now as tidNow } from "@atcute/tid";
	import type { Did } from "@atcute/lexicons/syntax";
	import ArrowLeftRight from "$icon/arrow-left-right";
	import FolderCode from "$icon/folder-code";
	import GitCommitVertical from "$icon/git-commit-vertical";
	import GitPullRequestCreate from "$icon/git-pull-request-create";
	import TriangleAlert from "$icon/triangle-alert";
	import { awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import { getBranch, getMergeBase } from "$lib/api/knotmirror";
	import { keepCommit, putPull } from "$lib/api/pull";
	import { pingIndexNow } from "$lib/api/indexnow";
	import { createEntitySubscription } from "$lib/api/graph";
	import {
		composeQuery,
		loadCompose,
		type ComposeData,
		type PullSource
	} from "$lib/api/pullCompose";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import AccountSelector from "$lib/components/auth/AccountSelector.svelte";
	import Button, { buttonIcon } from "$lib/components/ui/Button.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import MarkdownEditor from "$lib/components/ui/MarkdownEditor.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import type { PullRecord } from "$lib/api/records";
	import type { BranchEntry } from "$lib/api/repo";
	import type { SelectOption } from "$lib/components/ui/selectField";
	import type { RepoInfo } from "$lib/components/repo/types";
	import type { MarkupContext } from "$lib/markup";
	import { formatCount } from "$lib/format";
	import Separator from "$lib/components/ui/Separator.svelte";

	/** everything the route's load derived, passed through whole */
	interface Props {
		ownerHandle: string;
		repoName: string;
		repoDid: string;
		repo: RepoInfo;
		bobbinUrl: string;
		knotMirrorUrl: string;
		markup: MarkupContext;
		compose: ComposeData;
	}

	let { ownerHandle, repoName, repoDid, repo, bobbinUrl, knotMirrorUrl, markup, compose }: Props =
		$props();

	const auth = getAuth();
	const accounts = $derived(auth?.accounts ?? []);

	let picked = $state<string | null>(null);
	const acting = $derived(
		accounts.find((account) => account.did === (picked ?? auth?.currentDid))
	);

	// the load can't see the pick, a diverged one refetches the fork lane here
	let diverged = $state<ComposeData | null>(null);
	let laneLoading = $state(false);
	$effect(() => {
		if (!acting || acting.did === auth?.currentDid || compose.source !== "fork") {
			diverged = null;
			laneLoading = false;
			return;
		}
		const params = new SvelteURLSearchParams(
			composeQuery({
				source: compose.source,
				sourceBranch: compose.sourceBranch,
				targetBranch: compose.targetBranch,
				fork: compose.fork
			})
		);
		if (compose.patch) params.set("patch", compose.patch);
		let live = true;
		laneLoading = true;
		void loadCompose({
			config: { bobbinUrl, knotMirrorUrl },
			repo,
			viewer: { did: acting.did, handle: acting.handle },
			params,
			fetch: globalThis.fetch
		})
			.then((lane) => {
				if (!live) return;
				diverged = lane;
				laneLoading = false;
			})
			.catch(() => {
				if (!live) return;
				diverged = null;
				laneLoading = false;
			});
		return () => {
			live = false;
		};
	});
	const view = $derived(diverged ?? compose);
	const base = $derived(`/${ownerHandle}/${repoName}/pulls`);

	let title = $state("");
	let body = $state("");
	// patch mode is not supported
	let patch = $state(untrack(() => view.patch));

	// selects rewrite the url and the load recomputes
	const navigate = (
		change: Partial<Pick<ComposeData, "source" | "sourceBranch" | "targetBranch" | "fork">>
	) => {
		const next = {
			source: view.source,
			sourceBranch: view.sourceBranch,
			targetBranch: view.targetBranch,
			fork: view.fork,
			...change
		};
		// a mode change drops the other mode's branch pick, which no longer names
		// anything the new candidate list has
		if (change.source && change.source !== view.source) next.sourceBranch = "";
		if (change.fork && change.fork !== view.fork) next.sourceBranch = "";
		const query = composeQuery(next);
		void goto(resolve(`${base}/new${query ? `?${query}` : ""}` as "/"), {
			replaceState: true,
			noScroll: true,
			keepFocus: true
		});
	};

	const defaultHint = (branch: BranchEntry) => (branch.is_default ? "default" : undefined);

	const targetOptions = $derived(
		view.branches.map((branch): SelectOption => {
			// picking the source as the target would compare a branch with itself
			const isSource =
				view.source === "branch" &&
				Boolean(view.sourceBranch) &&
				branch.name === view.sourceBranch;
			return {
				value: branch.name,
				hint: isSource ? "source" : branch.isDefault ? "default" : undefined,
				disabled: isSource
			};
		})
	);

	const branchOptions = $derived(
		view.sourceBranches.map((branch, index): SelectOption => {
			const isTarget =
				Boolean(view.targetBranch) && branch.reference.name === view.targetBranch;
			return {
				value: branch.reference.name,
				// the list is recency sorted, so the head of it is the newest branch
				hint: isTarget ? "target" : index === 0 ? "new" : defaultHint(branch),
				disabled: isTarget
			};
		})
	);

	const forkBranchOptions = $derived(
		view.forkBranches.map((branch, index): SelectOption => ({
			value: branch.reference.name,
			hint: index === 0 ? "new" : defaultHint(branch)
		}))
	);

	// shared by every branch picker, so the copy cannot drift between them
	const branchSearch = {
		rich: true,
		searchPlaceholder: "Find a branch…",
		emptyLabel: "No branch matches"
	};

	const forkOptions = $derived(
		view.forks.map((fork): SelectOption => ({
			value: fork.repoDid,
			label: `${ownerHandle}/${fork.name}`
		}))
	);

	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (!auth || !acting) throw new Error("You must be signed in to open a pull request.");

		if (title.trim() === "") throw new Error("Title is required");
		if (!view.targetBranch) throw new Error("Target branch is required.");
		if (view.source === "patch") throw new Error("Patch based PR is currently unsupported.");
		if (!view.sourceBranch) throw new Error("Neither source branch nor patch supplied.");
		if (view.sourceRepoDid === repoDid && view.sourceBranch === view.targetBranch) {
			throw new Error("Source and target branch must be different.");
		}
		if (!knotMirrorUrl) {
			throw new Error("No knot mirror is configured, so branch refs can't be resolved.");
		}

		const agent = await auth.agentFor(acting.did as Did);

		// keepCommit pins against the record's at-uri, so the rkey is minted first
		const rkey = tidNow();
		const uri = `at://${agent.sub}/sh.tangled.repo.pull/${rkey}`;
		const mirror = createBobbinClient({ serviceUrl: knotMirrorUrl, fetch: globalThis.fetch });

		const [mergeBase, head] = await Promise.all([
			getMergeBase(mirror, {
				repo: view.sourceRepoDid,
				base: view.targetBranch,
				head: view.sourceBranch
			}),
			getBranch(mirror, { repo: view.sourceRepoDid, name: view.sourceBranch })
		]);

		// pin before the record lands, so gc can't drop the head in between
		console.log("keepCommit", {
			repo: view.sourceRepoDid,
			oid: head.hash,
			record: uri
		});
		await keepCommit(agent, view.sourceKnot, {
			repo: view.sourceRepoDid,
			oid: head.hash,
			record: uri
		});

		const createdAt = new Date().toISOString();
		const record: PullRecord = {
			$type: "sh.tangled.repo.pull",
			title,
			body,
			target: { repo: repoDid, branch: view.targetBranch } as PullRecord["target"],
			source: {
				repo: view.sourceRepoDid,
				branch: view.sourceBranch
			} as PullRecord["source"],
			rounds: [],
			versions: [{ base: mergeBase.commit, head: head.hash, createdAt }],
			createdAt: createdAt as PullRecord["createdAt"]
		};
		const saved = await putPull(agent, rkey, record);
		if (bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		// auto-subscribe the creator to notifications on this PR
		createEntitySubscription(agent, uri).catch((err) => {
			console.error("Failed to auto-subscribe to pull:", err);
		});

		if (typeof window !== "undefined") {
			const pullPath = window.location.pathname.replace(/\/new\/?$/, `/${rkey}`);
			pingIndexNow(`https://tangled.org${pullPath}`);
		}

		await goto(resolve(base as "/"));
	});

	const canSubmit = $derived(title.trim() !== "" && !save.loading);

	const PATCH_PLACEHOLDER = [
		"diff --git a/file.txt b/file.txt",
		"index 1234567..abcdefg 100644",
		"--- a/file.txt",
		"+++ b/file.txt"
	].join("\n");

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
		class="rounded-sm border px-md py-sm typography-paragraph-small {danger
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
		class={composeTab({ active: view.source === mode })}
		onclick={() => view.source !== mode && navigate({ source: mode })}
	>
		<span class="typography-paragraph-small font-medium text-foreground-default">{heading}</span
		>
		<span class="typography-paragraph-small text-foreground-muted">{description}</span>
	</button>
{/snippet}

<div class="flex flex-col">
	{#if view.prefillError}
		<div
			class="mb-md flex items-center gap-xs rounded-sm border border-border-danger bg-background-danger-subtle px-sm py-xs typography-paragraph-small text-foreground-danger"
		>
			<TriangleAlert class="size-3.5 shrink-0" aria-hidden="true" />
			<span>{view.prefillError}</span>
		</div>
	{/if}

	<form onsubmit={save.run} class="flex flex-col gap-xl">
		<section class="relative flex flex-col gap-sm">
			<div class={connector}></div>
			<div class="relative flex items-center gap-md">
				<div class="relative z-10 shrink-0">{@render stepNumber(1)}</div>
				<h3
					class="my-none typography-paragraph-small font-bold tracking-wide text-foreground-default"
				>
					Source
				</h3>
				<AccountSelector
					{accounts}
					bind:value={() => acting?.did ?? "", (did) => (picked = did)}
					label="Open as"
					disabled={save.loading}
					group="pull-compose"
					class="ml-auto"
				/>
			</div>
			<div class="ml-3xl flex flex-col gap-sm">
				<div
					class="flex items-center justify-stretch gap-2xs rounded-md border border-border-default bg-background-subtle p-1.5"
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

				{#if view.source === "patch"}
					<Field label="Merge into" class="max-w-80">
						{#snippet children({ id })}
							<Select
								{id}
								{...branchSearch}
								label="Merge into"
								options={targetOptions}
								value={view.targetBranch}
								placeholder={view.targetBranch ? undefined : "Target branch"}
								onSelect={(value) => navigate({ targetBranch: value })}
							/>
						{/snippet}
					</Field>
					<div class="flex flex-col gap-xs">
						<p class="my-none typography-paragraph-small text-foreground-muted">
							You can paste a <code>git diff</code> or a <code>git format-patch</code> patch
							series here.
						</p>
						<Textarea
							rows={12}
							bind:value={patch}
							class="resize-y typography-monospace-regular"
							placeholder={PATCH_PLACEHOLDER}
						/>
					</div>
				{:else}
					<div class="flex flex-col gap-sm md:flex-row md:flex-wrap">
						<Field label="Merge into" class="min-w-48">
							{#snippet children({ id })}
								<Select
									{id}
									{...branchSearch}
									label="Merge into"
									options={targetOptions}
									value={view.targetBranch}
									placeholder={view.targetBranch ? undefined : "Target branch"}
									onSelect={(value) => navigate({ targetBranch: value })}
								/>
							{/snippet}
						</Field>

						{#if view.source === "fork"}
							<Field label="Pull from" class="min-w-48">
								{#snippet children({ id })}
									<Select
										{id}
										options={forkOptions}
										value={view.fork}
										placeholder={view.fork ? undefined : "Select a fork"}
										disabled={laneLoading}
										onSelect={(value) => navigate({ fork: value })}
									/>
								{/snippet}
							</Field>
							{#if view.fork && view.forkBranches.length > 0}
								<Field label="Branch" class="min-w-48">
									{#snippet children({ id })}
										<Select
											{id}
											{...branchSearch}
											label="Branch"
											options={forkBranchOptions}
											value={view.sourceBranch}
											placeholder={view.sourceBranch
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
										value={view.sourceBranch}
										placeholder={view.sourceBranch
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

		<section class="relative flex flex-col gap-sm">
			<div class="{connector} -top-6"></div>
			<div class="relative flex items-center gap-md">
				<div class="relative z-10 shrink-0">{@render stepNumber(2)}</div>
				<h3
					class="my-none typography-paragraph-small font-bold tracking-wide text-foreground-default"
				>
					Review
				</h3>
			</div>
			<div class="ml-3xl flex flex-col gap-sm">
				{#if !view.showDetails}
					{@render notice(
						view.source === "patch"
							? "Paste a patch above to see a comparison."
							: "Pick a source and target above to see a comparison."
					)}
				{:else if view.source === "patch"}
					<!-- TODO: implement patch based PR -->
				{:else if view.commitsError}
					{@render notice(view.commitsError, true)}
				{:else if view.commits.length === 0}
					{@render notice(
						view.sourceBranch === view.targetBranch
							? "Source and target are the same branch, nothing to merge."
							: "No commits between target and source. Make sure your source branch has commits not on the target."
					)}
				{:else}
					<div
						class="flex min-w-0 items-center justify-between gap-sm typography-paragraph-small text-foreground-muted"
					>
						<span class="shrink-0">
							{formatCount(view.commits.length)}
							{view.commits.length === 1 ? "commit" : "commits"}
						</span>
						<span
							class="inline-flex items-center gap-xs truncate typography-monospace-small text-foreground-subtle"
						>
							<span>{view.targetBranch}</span>
							<ArrowLeftRight class="size-3.5 shrink-0" aria-hidden="true" />
							<span>{view.sourceBranch}</span>
						</span>
					</div>
					<ul class="m-none flex list-none flex-col gap-xs p-none">
						{#each view.commits as commit (commit.hash)}
							<li
								class="flex items-center gap-sm rounded-sm border border-border-default bg-background-default px-sm py-xs"
							>
								<GitCommitVertical
									class="size-3.5 shrink-0 text-foreground-subtle"
									aria-hidden="true"
								/>
								<span class="min-w-0 flex-1 truncate typography-paragraph-small">
									{commit.subject}
								</span>
								<span
									class="flex shrink-0 items-center gap-xs typography-paragraph-small text-foreground-muted"
								>
									{#if commit.when}<TimeAgo value={commit.when} />{/if}
									<code
										class="rounded-sm bg-background-inset px-xs py-3xs typography-monospace-small"
									>
										{commit.shortHash}
									</code>
								</span>
								<Separator orientation="vertical" class="-my-xs" />
								<span class="flex shrink-0 items-center gap-2xs">
									<CopyButton
										value={commit.hash}
										size="mini"
										label="Copy SHA"
										title="Copy SHA"
										class="text-foreground-subtle hover:bg-background-muted"
									/>
									<a
										href={resolve(
											`/${view.sourceRepoPath}/tree/${commit.hash}` as "/"
										)}
										class="rounded-sm p-2xs text-foreground-subtle hover:bg-background-muted"
										title="Browse repository at this commit"
									>
										<FolderCode
											class={buttonIcon({ size: "mini" })}
											aria-hidden="true"
										/>
									</a>
								</span>
							</li>
						{/each}
					</ul>
					<div
						class="rounded-sm border border-border-default bg-background-subtle px-md py-xl text-center typography-paragraph-small text-foreground-muted"
					>
						Diff preview (TODO)
					</div>
				{/if}
			</div>
		</section>

		{#if view.showDetails}
			<section class="relative flex flex-col gap-sm">
				<div
					class="{connector} -top-6 -bottom-12 mask-[linear-gradient(to_bottom,black_calc(100%-1.5rem),transparent)]"
				></div>
				<div class="relative flex items-center gap-md">
					<div class="relative z-10 shrink-0">{@render stepNumber(3)}</div>
					<h3
						class="my-none typography-paragraph-small font-bold tracking-wide text-foreground-default"
					>
						Details
					</h3>
				</div>
				<div class="ml-3xl flex flex-col gap-md">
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
