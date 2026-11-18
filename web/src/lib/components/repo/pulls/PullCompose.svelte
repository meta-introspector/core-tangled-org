<script lang="ts">
	import { untrack } from "svelte";
	import { SvelteURLSearchParams } from "svelte/reactivity";
	import { browser } from "$app/env";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import GitPullRequestCreate from "$icon/git-pull-request-create";
	import TriangleAlert from "$icon/triangle-alert";
	import { awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { gitTarget } from "#lib/api/gitclient.ts";
	import { formatPatchUrl } from "#lib/api/knotmirror.ts";
	import { getPatchStream } from "#lib/api/patchStream.ts";
	import { openPull } from "#lib/api/pull.ts";
	import { uploadPending, type PendingImage } from "#lib/api/markupBlobs.ts";
	import { didOf, gitOidOf } from "#lib/api/syntax.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import { pingIndexNow } from "#lib/api/indexnow.ts";
	import { createEntitySubscription } from "#lib/api/graph.ts";
	import { ifPublic } from "#lib/api/public.ts";
	import { composeQuery, loadCompose, type ComposeData } from "#lib/api/pullCompose.ts";
	import { loadDiff, type RepoDiffDeps, type RepoDiffSpec } from "#lib/api/repoDiff.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import type { PullCommitSelection } from "#lib/components/repo/pulls/pullCommitSelection.ts";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import { cobTarget, type BranchSummary } from "#lib/api/repo.ts";
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { SelectOption } from "#lib/components/ui/selectField.ts";
	import SourceSelector from "#lib/components/repo/SourceSelector.svelte";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";
	import type { MarkupContext } from "#lib/markup/index.ts";
	import { preferredDiffFold } from "#lib/components/repo/diffFold.svelte.ts";

	/** everything the route's load derived, passed through whole */
	interface Props {
		ownerHandle: string;
		repoName: string;
		repoDid: string;
		repo: GitRepoInfo;
		bobbinUrl: string;
		markup: MarkupContext;
		compose: ComposeData;
	}

	let { ownerHandle, repoName, repoDid, repo, bobbinUrl, markup, compose }: Props = $props();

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
			config: { bobbinUrl },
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
	const commits = $derived(view.commits);
	const hasChanges = $derived(view.showDetails && !view.commitsError && commits.length > 0);
	const base = $derived(`/${ownerHandle}/${repoName}/pulls`);

	let title = $state("");
	let body = $state("");
	let pending = $state<PendingImage[]>([]);
	// a new source branch brings a new top commit, so the fields follow it
	const topHash = $derived(commits[0]?.hash);
	$effect(() => {
		if (!topHash) return;
		const top = untrack(() => commits[0]);
		title = top.subject;
		body = top.body;
	});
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
			replace: true,
			reset: false
		});
	};

	// picking the branch on the other side swaps the two, so a pull never compares a branch with itself
	const pickTarget = (branch: string) =>
		view.source === "branch" && branch === view.sourceBranch
			? navigate({ targetBranch: branch, sourceBranch: view.targetBranch })
			: navigate({ targetBranch: branch });
	const pickSource = (branch: string) =>
		view.source === "branch" && branch === view.targetBranch
			? navigate({ sourceBranch: branch, targetBranch: view.sourceBranch })
			: navigate({ sourceBranch: branch });

	const defaultHint = (branch: BranchSummary) => (branch.isDefault ? "default" : undefined);

	const targetOptions = $derived(
		view.branches.map((branch): SelectOption => {
			const isSource =
				view.source === "branch" &&
				Boolean(view.sourceBranch) &&
				branch.name === view.sourceBranch;
			return {
				value: branch.name,
				hint: isSource ? "source" : branch.isDefault ? "default" : undefined
			};
		})
	);

	const branchOptions = $derived(
		view.sourceBranches.map((branch, index): SelectOption => {
			const isTarget = Boolean(view.targetBranch) && branch.name === view.targetBranch;
			return {
				value: branch.name,
				// the list is recency sorted, so the head of it is the newest branch
				hint: isTarget ? "target" : index === 0 ? "new" : defaultHint(branch)
			};
		})
	);

	const forkBranchOptions = $derived(
		view.forkBranches.map((branch, index): SelectOption => ({
			value: branch.name,
			hint: index === 0 ? "new" : defaultHint(branch)
		}))
	);

	const forkOptions = $derived(
		view.forks.map((fork): SelectOption => ({
			value: fork.repoDid,
			label: `${fork.owner}/${fork.name}`
		}))
	);

	let stagedRange = $state<Range | null>(null);
	$effect(() => {
		void view;
		stagedRange = null;
	});
	const commitRange = $derived<Range>(stagedRange ?? { start: 0, end: commits.length - 1 });
	const commitSelection = $derived<PullCommitSelection>({
		mode: "range",
		range: commitRange,
		oncommit: (range) => {
			stagedRange = range;
		}
	});

	const diffSpec = $derived<RepoDiffSpec>({
		kind: "diff",
		repo: view.sourceRepoDid as Did,
		version: {
			// the range is inclusive, so the diff starts at the parent of its bottom commit
			base: commits[commitRange.end + 1]?.hash ?? view.mergeBase,
			head: commits[commitRange.start]?.hash ?? commits[0]?.hash ?? ""
		}
	});

	const diffDeps = $derived<RepoDiffDeps>({
		ctx: createBobbinClient({ serviceUrl: bobbinUrl, fetch: globalThis.fetch }),
		git: gitTarget(
			{ bobbinUrl },
			{ uri: repo.uri, repoDid: view.sourceRepoDid },
			globalThis.fetch
		)
	});

	const diff = createLoad(async () => {
		if (!hasChanges || !diffSpec.version.base || !diffSpec.version.head) return undefined;
		return await loadDiff(diffDeps, diffSpec);
	});

	// one commit only, see PatchStream
	const patchUrl = $derived(
		hasChanges && diffSpec.version.base && commitRange.end === commitRange.start
			? formatPatchUrl(diffDeps.git.ctx.serviceUrl, {
					repo: view.sourceRepoDid,
					from: diffSpec.version.base,
					to: diffSpec.version.head
				})
			: undefined
	);
	const patchStream = $derived(
		browser && patchUrl && untrack(preferredDiffFold) === "expanded"
			? getPatchStream(patchUrl)
			: undefined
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
		if (!view.mergeBase || !view.sourceHead) {
			throw new Error(view.commitsError || "Could not compare source and target.");
		}
		const agent = await auth.agentFor(acting.did as Did);
		const blobs = await uploadPending(
			agent,
			createBobbinClient({ serviceUrl: auth.bobbinUrl }),
			didOf(repoDid),
			pending,
			body
		);

		const saved = await openPull(
			agent,
			cobTarget(repo),
			didOf(repoDid),
			{ title, body, blobs },
			view.targetBranch,
			{ base: gitOidOf(view.mergeBase), head: gitOidOf(view.sourceHead) },
			{ repo: didOf(view.sourceRepoDid), branch: view.sourceBranch }
		);
		if (bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		// auto-subscribe the creator to notifications on this PR
		const opened = ifPublic({ uri: saved.uri, private: repo.private });
		if (opened)
			createEntitySubscription(agent, opened).catch((err) => {
				console.error("Failed to auto-subscribe to pull:", err);
			});

		if (typeof window !== "undefined") {
			const pullPath = window.location.pathname.replace(
				/\/new\/?$/,
				`/${rkeyFromUri(saved.uri)}`
			);
			pingIndexNow(`https://tangled.org${pullPath}`);
		}

		await goto(resolve(base as "/"));
	});

	const canSubmit = $derived(title.trim() !== "" && !save.loading);
</script>

{#snippet notice(message: string, danger = false)}
	<div
		class="rounded-md border px-md py-sm typography-paragraph-small {danger
			? 'border-border-danger bg-background-danger-subtle text-foreground-danger'
			: 'border-border-default bg-background-subtle text-foreground-muted'}"
	>
		{message}
	</div>
{/snippet}

<div class="flex flex-col gap-md">
	<Card class="py-xl">
		{#if view.prefillError}
			<div
				class="mb-md flex items-center gap-xs rounded-md border border-border-danger bg-background-danger-subtle px-sm py-xs typography-paragraph-small text-foreground-danger"
			>
				<TriangleAlert class="size-3.5 shrink-0" aria-hidden="true" />
				<span>{view.prefillError}</span>
			</div>
		{/if}

		<form onsubmit={save.run} class="flex flex-col pl-xl">
			<section
				class="relative flex flex-col gap-sm border-l border-border-default pb-3xl pl-xl"
			>
				<StepMarker class="absolute top-0 -left-3">1</StepMarker>
				<h3 class="my-none typography-paragraph-large font-medium text-foreground-default">
					Source
				</h3>
				<SourceSelector
					source={view.source}
					sourceBranch={view.sourceBranch}
					targetBranch={view.targetBranch}
					fork={view.fork}
					{targetOptions}
					{branchOptions}
					{forkBranchOptions}
					{forkOptions}
					forkDisabled={laneLoading}
					bind:patch
					onSource={(mode) => navigate({ source: mode })}
					onTargetBranch={pickTarget}
					onSourceBranch={pickSource}
					onFork={(value) => navigate({ fork: value })}
				/>
			</section>

			<section
				class="relative flex flex-col gap-sm border-l border-border-default pl-xl [border-image:linear-gradient(var(--color-border-default),transparent)_1]"
			>
				<StepMarker class="absolute top-0 -left-3">2</StepMarker>
				<h3 class="my-none typography-paragraph-large font-medium text-foreground-default">
					Details
				</h3>
				{#if !view.showDetails}
					{@render notice(
						view.source === "patch"
							? "Paste a patch above to describe your change."
							: "Pick a source and target above to describe your change."
					)}
				{:else}
					<div class="flex flex-col gap-md">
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
									owner={repoDid}
									bind:pending
									disabled={save.loading}
								/>
							{/snippet}
						</Field>

						<ErrorAlert label={save.error} />

						<div class="flex items-center justify-end gap-xs">
							<AccountSelector
								{accounts}
								bind:value={() => acting?.did ?? "", (did) => (picked = did)}
								label="Open as"
								disabled={save.loading}
								group="pull-compose"
								class="mr-auto"
							/>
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
				{/if}
			</section>
		</form>
	</Card>

	{#if view.showDetails && view.source !== "patch"}
		<Card padding="small" class="space-y-xs">
			{#if view.commitsError}
				{@render notice(view.commitsError, true)}
			{:else if commits.length === 0}
				{@render notice(
					view.sourceRepoDid === repoDid && view.sourceBranch === view.targetBranch
						? "Source and target are the same branch, nothing to merge."
						: "No commits between target and source. Make sure your source branch has commits not on the target."
				)}
			{:else}
				<PullCommitListHeader {commits} selection={commitSelection} />
				<PullCommitList {ownerHandle} {repoName} {commits} selection={commitSelection} />
			{/if}
		</Card>
	{/if}

	{#if hasChanges}
		<DiffView
			deps={diffDeps}
			diff={diff.data}
			error={diff.error}
			loading={diff.loading}
			{patchUrl}
			patch={patchStream}
			treeOpen={false}
		/>
	{/if}
</div>
