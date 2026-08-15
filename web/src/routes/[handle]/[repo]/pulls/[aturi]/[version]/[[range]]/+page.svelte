<script lang="ts">
	import { browser } from "$app/environment";
	import { rawHref, routePath } from "$lib/routes";
	import Pencil from "$icon/pencil";
	import { createBobbinClient } from "$lib/api/client";
	import { mergeCheck } from "$lib/api/gitmirror";
	import { getBranch } from "$lib/api/knotmirror";
	import { editPull } from "$lib/api/pull";
	import { activeCommitId, activeVersion, seeAll } from "$lib/api/pullRoute";
	import { createLoad } from "$lib/action.svelte";
	import { resizable } from "$lib/actions/resizable";
	import { getAuth } from "$lib/auth.svelte";
	import { renderMarkup } from "$lib/markup";
	import RepoHeader from "$lib/components/repo/RepoHeader.svelte";
	import RepoTabs from "$lib/components/repo/RepoTabs.svelte";
	import IssueBody from "$lib/components/repo/issues/IssueBody.svelte";
	import IssueForm from "$lib/components/repo/issues/IssueForm.svelte";
	import IssueHeader from "$lib/components/repo/issues/IssueHeader.svelte";
	import IssueLabelPanel from "$lib/components/repo/issues/IssueLabelPanel.svelte";
	import PullCommitList from "$lib/components/repo/pulls/PullCommitList.svelte";
	import PullDiffPanel from "$lib/components/repo/pulls/PullDiffPanel.svelte";
	import PullDiscussion from "$lib/components/repo/pulls/PullDiscussion.svelte";
	import PullInfoBar from "$lib/components/repo/pulls/PullInfoBar.svelte";
	import PullMetaPanel from "$lib/components/repo/pulls/PullMetaPanel.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import type { PullState } from "$lib/api/records";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { CommentView, ThreadInput } from "$lib/components/comment/comments";
	import type { CommitSummary } from "$lib/components/repo/types";

	let { data } = $props();

	const auth = getAuth();

	let pull = $derived(data.pull);
	let view = $derived(data.view);
	let active = $derived(activeVersion(view));

	// close, merge and reopen change the state locally first, because bobbin has no
	// read-your-writes. a read directly after the write still gives the old state. the
	// override stays only until the next load, when bobbin is in sync again
	let stateOverride = $state<PullState | undefined>();
	$effect(() => {
		void data.pull.state;
		stateOverride = undefined;
	});
	const pullState = $derived(stateOverride ?? pull.state);

	// an edit overrides the title and the body for the same reason, because bobbin gets the
	// new record only after it ingests the write. a new value for `pull` would also reset
	// `versions`, which holds the local comments, so the edit keeps its own override
	let editing = $state(false);
	let edited = $state<{ title: string; body: string; bodyHtml: string | null }>();
	$effect(() => {
		void data.pull.title;
		edited = undefined;
	});
	const title = $derived(edited?.title ?? pull.title);
	const body = $derived(edited?.body ?? pull.body);
	const bodyHtml = $derived(edited ? edited.bodyHtml : pull.bodyHtml);

	const savePull = async (input: { title: string; body: string }) => {
		const agent = auth.agent;
		if (!agent) return;
		await editPull(agent, pull.rkey, input);
		edited = {
			...input,
			bodyHtml: input.body
				? await renderMarkup(input.body, data.markup).catch(() => null)
				: null
		};
		editing = false;
	};

	const head = $derived(pull.versions.at(-1)?.head);

	// the merge check runs in the browser after the paint, and does not hold up the loader,
	// because it is a real 3-way merge on gitmirror. `createLoad` runs it again when the
	// head of the pull moves
	const check = createLoad(async () => {
		if (pullState !== "open" || !data.repo.repoDid || !head) return undefined;
		const mirror = createBobbinClient({
			serviceUrl: data.publicConfig.knotMirrorUrl,
			fetch: globalThis.fetch
		});
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		// gitmirror compares two commits, so this code first resolves the target branch to
		// its tip
		const target = await getBranch(mirror, {
			repo: data.repo.repoDid,
			name: pull.targetBranch
		});
		// SAFETY: both are repo record dids, minted and served by bobbin.
		return await mergeCheck(bobbin, {
			targetRepo: data.repo.repoDid as Did,
			targetCommit: target.hash,
			sourceRepo: data.sourceRepoDid as Did,
			sourceCommit: head
		});
	});

	// the appview shows one flat "merge check failed" for every failure mode
	const actions = $derived({
		...data.actions,
		mergeCheck: check.error
			? { error: "merge check failed" }
			: check.data
				? { conflicts: check.data.conflicts }
				: undefined
	});

	// the comments in the discussion column are grouped by round, so the page keeps its
	// own copy and patches the correct group locally. this is the same shape as the
	// insert, update and remove on the issue page, but a pull has no reply threads
	let versions = $derived(pull.versions);

	const patchRound = (round: number, next: (comments: CommentView[]) => CommentView[]) => {
		versions = versions.map((version, index) =>
			index === round ? { ...version, comments: next(version.comments) } : version
		);
	};

	const insertComment = (round: number, { comment }: ThreadInput) =>
		patchRound(round, (comments) => [...comments, comment]);

	const updateComment = ({ comment }: ThreadInput) => {
		versions = versions.map((version) => ({
			...version,
			comments: version.comments.map((c) => (c.uri === comment.uri ? comment : c))
		}));
	};

	const removeComment = (uri: string) => {
		versions = versions.map((version) => ({
			...version,
			comments: version.comments.filter((c) => c.uri !== uri)
		}));
	};

	const short = (hash: string) => hash.slice(0, 8);

	// the at-uri sits outside `resolve`, which would drop the empty segment in `at://`
	let pullsBase = $derived(routePath(`/${data.repo.ownerHandle}/${data.repo.name}/pulls`));
	let href = $derived((version: number | string, range?: string) =>
		rawHref(`${pullsBase}/${data.uri}/${version}${range ? `/${range}` : ""}`)
	);
	// the appview's interdiff button always steps back exactly one version
	let interdiffRange = $derived(`${active - 1}..${active}`);

	// a commit row narrows the current view. in a diff it narrows to its own range, in
	// an interdiff to its own change. the appview links 8-character hashes and resolves
	// them on the server, but `git.temp2.getDiff` takes a full sha only, so these links
	// carry the full sha
	let commitHref = $derived((commit: CommitSummary) =>
		view.mode === "interdiff"
			? href(interdiffRange, commit.changeId)
			: href(view.version, `${commit.parent ?? ""}..${commit.hash}`)
	);
	let seeAllHref = $derived(
		view.mode === "interdiff"
			? href(`${view.version1}..${view.version2}`, "all")
			: href(view.version)
	);

	// the discussion column collapses on desktop, and below lg it is a bottom sheet, so
	// the page holds the state that the diff toolbar and the column read
	let discussionOpen = $state(true);
	let railOpen = $state(true);
	let rail = $state<HTMLElement>();

	// while the sheet is open on mobile, it dims the page and stops the page scroll
	let sheetUp = $derived(discussionOpen && railOpen);
	$effect(() => {
		if (!browser) return;
		const mobile = !window.matchMedia("(min-width: 1024px)").matches;
		document.body.style.overflow = mobile && sheetUp ? "hidden" : "";
		return () => (document.body.style.overflow = "");
	});
</script>

<svelte:head>
	<title
		>{title} &middot; Pull Request #{pull.rkey} &middot; {data.repo.ownerHandle}/{data.repo
			.name} &middot; Tangled</title
	>
</svelte:head>

{#snippet pullActions()}
	<button
		type="button"
		aria-label="Edit pull request"
		class="cursor-pointer text-foreground-subtle hover:text-foreground-default"
		onclick={() => (editing = true)}
	>
		<Pencil class="size-3" />
	</button>
{/snippet}

<!--
	this page builds its own layout, which no other repo page does. the discussion
	column goes down the full page height next to the repo header and tabs, and the
	diff below it needs the full viewport width, so only the conversation half stays
	inside the reading column
-->
<div class="group/pr-layout flex px-1">
	<div class="min-w-0 flex-1">
		<!-- max-w-5xl is the layout's max-w-screen-lg, in the spelling the linter accepts -->
		<div class="mx-auto max-w-5xl">
			<RepoHeader
				repo={data.repo}
				counts={data.counts}
				viewerStarRkey={data.viewerStarRkey}
			/>
			<RepoTabs repo={data.repo} counts={data.counts} active="pulls" />

			<div class="mb-4 grid grid-cols-1 gap-4 lg:grid-cols-[4fr_1fr]">
				<div class="min-w-0">
					<TabPanel>
						{#if editing}
							<IssueForm
								mode="edit"
								repoDid={data.repo.repoDid ?? ""}
								markup={data.markup}
								{title}
								{body}
								bodyPlaceholder="Describe your pull request. Markdown is supported."
								submit={savePull}
								oncancel={() => (editing = false)}
							/>
						{:else}
							<IssueHeader {title} rkey={pull.rkey} />
							<PullInfoBar
								state={pullState}
								authorHandle={pull.author.handle}
								authorDid={pull.author.did}
								createdAt={pull.createdAt}
								ownerHandle={data.repo.ownerHandle}
								repoName={data.repo.name}
								targetBranch={pull.targetBranch}
								sourceBranch={pull.source?.branch}
								actions={data.actions.isAuthor ? pullActions : undefined}
							/>
							<!-- todo: reactions, after the loader returns them -->
							<IssueBody {body} {bodyHtml} />
						{/if}
					</TabPanel>
				</div>

				<div
					class="flex min-w-0 flex-col gap-6 lg:col-start-2 lg:row-span-2 lg:row-start-1"
				>
					<IssueLabelPanel />
					<PullMetaPanel
						uri={data.uri}
						repoFullName={`${data.repo.ownerHandle}/${data.repo.name}`}
					/>
				</div>

				<div class="lg:col-start-1 lg:row-start-2">
					<h2 id="commits" class="mb-2 typography-heading-4">Commits</h2>
					{#if data.commitsError}
						<div
							class="flex min-h-32 w-full items-center justify-center rounded-sm border border-border-danger bg-background-danger-subtle p-4 typography-paragraph-regular text-foreground-danger"
						>
							<span>{data.commitsError}</span>
						</div>
					{:else}
						<PullCommitList
							commits={data.commits}
							hrefFor={commitHref}
							{seeAllHref}
							seeAll={seeAll(view)}
							activeCommitId={activeCommitId(view)}
						/>
					{/if}
				</div>
			</div>
		</div>

		<!-- this panel goes edge to edge on purpose, and that is why the page draws its
		     own repo header in place of the layout header -->
		<PullDiffPanel
			diff={data.diff}
			diffError={data.diffError}
			diffStyle={data.diffStyle}
			isInterdiff={view.mode === "interdiff"}
			version={view.mode === "diff" ? view.version : active}
			version1={view.mode === "interdiff" ? view.version1 : undefined}
			version2={view.mode === "interdiff" ? view.version2 : undefined}
			baseLabel={view.mode === "diff"
				? view.isDiffBase
					? "base"
					: short(view.base)
				: undefined}
			headLabel={view.mode === "diff"
				? view.isDiffHead
					? "head"
					: short(view.head)
				: undefined}
			changeLabel={view.mode === "interdiff" && view.changeId
				? short(view.changeId)
				: undefined}
			diffHref={href(active)}
			interdiffHref={href(interdiffRange)}
			canInterdiff={active > 0}
			{discussionOpen}
			onToggleDiscussion={() => (discussionOpen = true)}
		/>
	</div>

	<!-- the scrim of the mobile sheet. a click on it closes the sheet -->
	<div
		class="fixed inset-0 z-20 bg-alpha-dark-50 transition-opacity duration-300 lg:hidden {sheetUp
			? 'opacity-100'
			: 'pointer-events-none opacity-0'}"
		role="presentation"
		onclick={() => (railOpen = false)}
	></div>

	{#if discussionOpen}
		<div
			class="group sticky top-12 hidden max-h-screen w-4 shrink-0 cursor-col-resize flex-col items-center justify-center lg:flex"
			role="separator"
			aria-orientation="vertical"
			aria-label="Resize discussion panel"
			use:resizable={{ target: () => rail, direction: "after" }}
		>
			<div
				class="h-16 w-1 rounded-full bg-border-strong transition-all group-hover:h-24 group-hover:bg-foreground-subtle group-[.resizing]:h-24"
			></div>
		</div>

		<div
			bind:this={rail}
			id="discussion"
			class="fixed right-0 bottom-0 z-30 max-h-[calc(100vh-10rem)] w-full rounded-t-2xl bg-background-inset lg:sticky lg:top-0 lg:block lg:max-h-screen lg:w-[25vw] lg:max-w-[50vw] lg:bg-transparent"
		>
			<PullDiscussion
				state={pullState}
				{versions}
				authorHandle={pull.author.handle}
				authorDid={pull.author.did}
				subjectUri={data.uri}
				subjectCid={pull.cid}
				activeVersion={active}
				versionHref={href}
				markup={data.markup}
				{actions}
				onstatechange={(next) => (stateOverride = next)}
				onsubmitted={insertComment}
				onedited={updateComment}
				ondeleted={removeComment}
				bind:open={railOpen}
				onclose={() => (discussionOpen = false)}
			/>
		</div>
	{/if}
</div>
