<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { DISCUSSION_WIDTH } from "#lib/components/repo/pulls/discussionWidth.ts";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import {
		base,
		bobbinUrl,
		mockPullFetch,
		pullAuthor,
		pullCollaborator,
		pullComments,
		pullCommits,
		pullFiles,
		pullHead,
		pullRkey,
		pullUri,
		pullVersions,
		repoDid,
		sourceBranch,
		sourceRepoDid,
		targetBranch,
		type FixtureFile,
		type PullFetchOptions
	} from "#fixtures/pull.ts";
	import { pullDatasets, type PullDatasetName } from "#fixtures/pullWorstCase.ts";
	import DatasetToggle from "#storybook/DatasetToggle.svelte";
	import PullViewRoute from "./+page.svelte";
	import { accessFor } from "#lib/api/access.ts";
	import { NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
	import type { TicketState } from "#lib/api/records.ts";
	import type { Did } from "#lib/api/syntax.ts";
	import type { PullView } from "#lib/api/pullRoute.ts";
	import type { CommentView } from "#lib/components/comment/comments.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import type { CommitSummary } from "#lib/api/repo.ts";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import { serviceAuth } from "#storybook/respond.ts";

	type PullViewRouteData = ComponentProps<typeof PullViewRoute>["data"];

	const repo = {
		uri: "at://did:plc:tangled/sh.tangled.repo.repo/3abc",
		rkey: "3abc",
		name: "core",
		ownerDid: "did:plc:tangled",
		ownerHandle: "tangled.org",
		repoDid,
		knot: "knot.example.test",
		spindle: "spindle.example.test",
		git: { defaultBranch: "main", isEmpty: false }
	};

	const body = `Notifications land in the sidebar, and a visit marks them read.

- \`markEntityVisited\` moves onto the notification store
- the unread toggle is gone; the list is always chronological
- mentions fan out through deliberi

Depends on the hydrant filter change, so this is stacked on \`sv-fe\`.`;

	const pull = {
		uri: pullUri,
		cid: "bafyreib2rxk3rh6kzwq6yhkp6bd4vjxj3xj2xj2xj2xj2xj2xj2xj2xj2a",
		rkey: pullRkey,
		title: "web: wire up notifs ui",
		body,
		state: "open" as TicketState,
		createdAt: "2026-08-16T09:00:00Z",
		targetBranch,
		author: pullAuthor,
		repo: {
			did: repoDid,
			slug: "core",
			createdAt: "2025-01-01T00:00:00Z",
			owner: { did: repo.ownerDid, handle: repo.ownerHandle }
		},
		source: { repo: sourceRepoDid as Did, branch: sourceBranch },
		versions: pullVersions
	};

	const latest: PullView = {
		mode: "diff",
		version: pullVersions.length - 1,
		base,
		head: pullHead
	};

	interface Overrides {
		counts?: { stars: number; issues: number; pulls: number; forks: number };
		pull?: Partial<typeof pull>;
		view?: PullView;
		comments?: CommentView[];
		viewerCanPush?: boolean;
		versionsFailed?: boolean;
		commitsFailed?: boolean;
		commentsFailed?: boolean;
	}

	const pageData = ({
		counts = { stars: 128, issues: 12, pulls: 7, forks: 19 },
		pull: pullOver,
		view = latest,
		comments = pullComments,
		viewerCanPush = false,
		versionsFailed = false,
		commitsFailed = versionsFailed,
		commentsFailed = false,
		commits = commitsFailed ? [] : pullCommits
	}: Overrides & { commits?: typeof pullCommits } = {}) => {
		const loaded = {
			publicConfig: { bobbinUrl },
			counts,
			viewerAccess: Promise.resolve(accessFor(viewerCanPush ? "collaborator" : "none")),
			labels: Promise.resolve(NO_SUBJECT_LABELS),
			discussionWidth: DISCUSSION_WIDTH,
			repo,
			uri: pullUri,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			pull: { ...pull, ...pullOver },
			commits,
			comments,
			view,
			versionsFailed,
			commitsFailed,
			commentsFailed
		};
		return { ...loaded, page: Promise.resolve(loaded) } as unknown as PullViewRouteData;
	};

	const data = pageData();

	const asAuthor = { accounts: [pullAuthor] };
	const asReviewer = { accounts: [pullCollaborator] };

	// the page builds its bobbin and mirror clients off `globalThis.fetch` when it
	// mounts, so the mock has to be in place before the story renders
	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const original = window.fetch;
		window.fetch = mockPullFetch((parameters.pullFetch ?? {}) as PullFetchOptions);
		return () => {
			window.fetch = original;
		};
	};

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const diffRendered = async ({ canvas }: PlayContext) => {
		const card = await canvas.findByText("/notifications.svelte.ts", {}, { timeout: 5000 });
		await expect(card.parentElement).toHaveTextContent(
			/^src\/lib\s*\/notifications\.svelte\.ts$/
		);
		await waitFor(
			() =>
				expect(
					card.closest("diffs-container")?.shadowRoot?.querySelector("[data-diff]")
				).not.toBeNull(),
			{ timeout: 5000 }
		);
	};

	const headPipeline = (
		status: PipelineSummary["workflows"][number]["status"]
	): PipelineSummary => ({
		id: "3mpipeline",
		sha: pullHead,
		createdAt: "2026-08-18T14:20:00Z",
		trigger: { kind: "pull_request", targetRef: targetBranch, sourceLabel: sourceBranch },
		workflows: [{ name: "ci.yml", status, duration: 0 }]
	});
	const blocked = headPipeline("blocked");
	const workflowRow = (status: string) => `[data-testid="workflowName"][data-status="${status}"]`;
	// the approval mints a service token through the reviewer's pds
	const asApprover = { accounts: [pullCollaborator], respond: serviceAuth };

	const changedWorkflows = [".tangled/workflows/ci.yml", ".tangled/workflows/release.yml"];
	const workflowsChanged = {
		commits: pullCommits,
		head: pullHead,
		files: [
			...pullFiles,
			...changedWorkflows.map((path) => ({ path, row: 0, next: "engine: dummy\n" }))
		]
	};

	const openApproval = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: "Approve CI" }));
		const dialog = within(document.body).getByRole("dialog");
		await waitFor(() => expect(dialog).toBeVisible());
		return dialog;
	};

	// one switch over every dataset, so the same page can be read with kind data and
	// with the worst a real pull carries
	const datasetOptions: { value: PullDatasetName; label: string }[] = [
		{ value: "demo", label: "Demo data" },
		{ value: "worst", label: "Worst case" },
		{ value: "empty", label: "Empty" },
		{ value: "one", label: "One" },
		{ value: "huge", label: "1,000 commits" }
	];

	let activeDataset: PullDatasetName = "worst";

	const datasetPage = (name: PullDatasetName) => {
		activeDataset = name;
		if (name === "demo") return pageData({ viewerCanPush: true });
		const set = pullDatasets[name];
		return pageData({
			viewerCanPush: true,
			counts: set.counts,
			comments: set.comments,
			view: {
				mode: "diff",
				version: Math.max(set.versions.length - 1, 0),
				base,
				head: set.fetch.head
			},
			pull: {
				title: set.title,
				body: set.body,
				targetBranch: set.targetBranch,
				author: { did: pullAuthor.did, handle: set.authorHandle as string },
				source: { repo: repoDid as Did, branch: set.sourceBranch },
				versions: set.versions,
				reactions: set.reactions
			} as Partial<typeof pull>,
			commits: set.commits
		} as Overrides);
	};

	const installDatasetFetch = () => {
		const original = window.fetch;
		window.fetch = ((input: RequestInfo | URL, init?: RequestInit) =>
			mockPullFetch({
				conflicted: true,
				sourceHead: "d".repeat(40),
				dataset: activeDataset === "demo" ? undefined : pullDatasets[activeDataset].fetch
			})(input, init)) as typeof fetch;
		return () => {
			window.fetch = original;
		};
	};

	const calls = { getRef: 0, mergeCheck: 0 };
	const countCalls = () => {
		const mocked = window.fetch;
		calls.getRef = calls.mergeCheck = 0;
		window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
			const url = new URL(
				String(input instanceof Request ? input.url : input),
				location.href
			);
			const name = url.pathname.split(".").at(-1);
			if (name === "getRef" || name === "mergeCheck") calls[name]++;
			return mocked(input, init);
		}) as typeof fetch;
		return () => {
			window.fetch = mocked;
		};
	};

	const mergedCommits: CommitSummary[] = [
		{
			hash: "ebf196a3c84d2e07b1f59a6d3c0e8b72f4a19d65",
			shortHash: "ebf196a3",
			subject:
				"knot2/{knot-cobs,knot-xrpc},docs: let collaborators add, change and remove label definitions",
			body: "Signed-off-by: dawn <dawn@tangled.org>",
			authorName: "dawn",
			authorEmail: "dawn@tangled.org",
			when: "2026-11-11T10:00:00Z",
			parent: "0f188a26d1b7e94c3a05f28e6b9d7c41a3e5f082",
			changeId: "xtltpmvqzwkrsnyoulxmqpvtkzrwnsyo",
			commentCount: 0,
			stat: { insertions: 119, deletions: 11 }
		},
		{
			hash: "0f188a26d1b7e94c3a05f28e6b9d7c41a3e5f082",
			shortHash: "0f188a26",
			subject:
				"web/labels: let collaborators add and delete labels from the sidebar and settings",
			body: "Signed-off-by: dawn <dawn@tangled.org>",
			authorName: "dawn",
			authorEmail: "dawn@tangled.org",
			when: "2026-11-11T09:30:00Z",
			parent: base,
			changeId: "nyxxzxsolrkqwtpmvyzsnoxkrlqwmtpv",
			commentCount: 0,
			stat: { insertions: 53, deletions: 52 }
		}
	];

	const changedFile = (
		path: string,
		row: number,
		insertions: number,
		deletions: number
	): FixtureFile => {
		const context = Array.from({ length: 6 }, (_, i) => `let field_${i} = read(${i});`);
		const removed = Array.from({ length: deletions }, (_, i) => `let old_${i} = read(${i});`);
		const added = Array.from({ length: insertions }, (_, i) => `let next_${i} = read(${i});`);
		return {
			path,
			row,
			old: [...context, ...removed, ...context].join("\n") + "\n",
			next: [...context, ...added, ...context].join("\n") + "\n"
		};
	};

	const mergedFiles: FixtureFile[] = [
		changedFile("knot2/crates/knot-cobs/src/label.rs", 0, 1, 1),
		changedFile("knot2/crates/knot-cobs/src/social.rs", 0, 54, 3),
		changedFile("knot2/crates/knot-xrpc/src/social.rs", 0, 5, 2),
		changedFile("knot2/crates/knot-xrpc/src/tests.rs", 0, 58, 4),
		changedFile("web/src/lib/api/access.ts", 1, 4, 0),
		changedFile("web/src/lib/api/labels.ts", 1, 1, 1),
		changedFile("docs/src/content/docs/guides/access.md", 0, 1, 1),
		changedFile("web/src/lib/components/repo/SubjectLabelPanel.svelte", 1, 1, 1),
		changedFile("web/src/lib/components/settings/RepoGeneralForm.svelte", 1, 45, 48),
		changedFile("web/src/routes/[handle]/[repo]/settings/labels/new/+page.ts", 1, 2, 2)
	];

	const mergedAuthor = { did: "did:plc:ptrpet" as Did, handle: "ptr.pet" };

	const mergedComment = (rkey: string, did: string, handle: string, body: string) => ({
		uri: `at://${did}/sh.tangled.feed.comment/${rkey}`,
		rkey,
		authorDid: did,
		authorHandle: handle,
		createdAt: "2026-11-11T11:00:00Z",
		body
	});

	const skeletonData = pageData({
		counts: { stars: 1400, issues: 337, pulls: 42, forks: 233 },
		pull: {
			rkey: "4743",
			title: "let collaborators add, change and remove label definitions",
			body: "Signed-off-by: dawn <dawn@tangled.org>",
			state: "completed",
			createdAt: "2026-11-11T10:30:00Z",
			targetBranch: "master",
			author: mergedAuthor,
			source: { repo: repoDid as Did, branch: "dwn/collab-labeldef" },
			versions: [{ base, head: mergedCommits[0].hash, createdAt: "2026-11-11T10:30:00Z" }],
			reactions: [
				{ kind: "👍", count: 3, users: [], isReacted: false }
			] satisfies ReactionGroup[]
		} as unknown as Partial<typeof pull>,
		view: { mode: "diff", version: 0, base, head: mergedCommits[0].hash },
		comments: [
			mergedComment("3mlboltless", "did:plc:boltless", "boltless.me", "test"),
			mergedComment("3mlptrpet", mergedAuthor.did, mergedAuthor.handle, "test"),
			mergedComment("3mlanirudh", "did:plc:anirudh", "anirudh.fi", "g")
		],
		commits: mergedCommits
	} as Overrides & { commits: CommitSummary[] });

	const mergedPipeline: PipelineSummary = {
		id: "3mlabeldef",
		sha: mergedCommits[0].hash,
		createdAt: "2026-11-11T10:31:00Z",
		trigger: {
			kind: "pull_request",
			targetRef: "master",
			sourceLabel: "dwn/collab-labeldef"
		},
		workflows: [
			{ name: "commit-lint.yml", status: "success", duration: 25_000 },
			{ name: "fmt.yml", status: "success", duration: 24_000 },
			{ name: "test.yml", status: "success", duration: 108_000 }
		]
	};

	const holdFileContents = () => {
		const mocked = window.fetch;
		window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
			const url = new URL(
				String(input instanceof Request ? input.url : input),
				location.href
			);
			const name = url.pathname.split(".").at(-1);
			if (name === "getBlob" || name === "getEntry") return new Promise<Response>(() => {});
			return mocked(input, init);
		}) as typeof fetch;
		const held = window.fetch;
		return () => {
			if (window.fetch === held) window.fetch = mocked;
		};
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullViewPage",
		component: PullViewRoute,
		tags: ["autodocs"],
		args: { data },
		parameters: { layout: "fullscreen", notifications: true },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Skeleton fixture"
	args={{ data: skeletonData }}
	parameters={{
		auth: true,
		pullFetch: {
			pipeline: mergedPipeline,
			dataset: { commits: mergedCommits, head: mergedCommits[0].hash, files: mergedFiles }
		}
	}}
	beforeEach={holdFileContents}
/>

<Story
	name="Pending"
	args={{ data: { ...data, page: new Promise(() => {}) } }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector(".bone-shimmer")).not.toBeNull();
	}}
/>

<Story
	name="Signed out"
	parameters={{ auth: false }}
	play={async (context) => {
		const { canvas } = context;
		await expect(canvas.getAllByText("Open").at(-1)!).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await diffRendered(context);
	}}
/>

<Story
	name="As reviewer"
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("button", { name: /subscribe/i })).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await expect(canvas.queryByRole("button", { name: "Resubmit" })).toBeNull();
	}}
/>

<Story
	name="As author"
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("button", { name: "Close" })).toBeEnabled();
		await expect(canvas.queryByRole("button", { name: /rebase & merge/i })).toBeNull();
	}}
/>

<Story
	name="Conflicted"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asAuthor, pullFetch: { conflicted: true } }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /rebase & merge/i })).toBeDisabled()
		);
		// a conflicted file is a link into the diff, and the diff virtualizes its
		// cards: the click has to hand the scroller the file instead of leaving
		// the browser hunting for an element id that never exists
		const conflict = await waitFor(() =>
			canvas.getByTitle("src/lib/components/notifications/NotificationList.svelte")
		);
		await expect(conflict).toHaveAttribute(
			"href",
			"#file-src/lib/components/notifications/NotificationList.svelte"
		);
		await userEvent.click(conflict);
		await waitFor(() => expect(window.scrollY).toBeGreaterThan(0), {
			timeout: 5000
		});
	}}
/>

<Story
	name="Conflicts overlay the discussion"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asAuthor, pullFetch: { conflicted: true } }}
	play={async ({ canvas }) => {
		const summary = await waitFor(() =>
			canvas.getAllByTestId("conflictsSummary").find((node) => node.checkVisibility())!
		);
		const comment = await waitFor(() => canvas.getAllByTestId("roundGroup")[0]!);
		const file = summary.closest("details")!.querySelector('[data-testid="conflictedFile"]')!;
		const top = () => comment.getBoundingClientRect().top;
		const before = top();
		await userEvent.click(summary);
		await waitFor(() => expect(file).toBeVisible());
		await new Promise((resolve) => setTimeout(resolve, 600));
		await expect(top()).toBeCloseTo(before, 0);
		await userEvent.click(summary);
		await new Promise((resolve) => setTimeout(resolve, 600));
		await expect(file).not.toBeVisible();
		await expect(top()).toBeCloseTo(before, 0);
	}}
/>

<Story
	name="With push access"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asReviewer, pullFetch: { pipeline: blocked } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByRole("button", { name: "Approve CI" })).toBeEnabled();
	}}
/>

<Story
	name="CI approval needs push access"
	args={{ data: pageData() }}
	parameters={{ auth: asReviewer, pullFetch: { pipeline: blocked } }}
	play={async ({ canvas, canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelector(workflowRow("blocked"))).not.toBeNull()
		);
		await expect(canvas.queryByRole("button", { name: "Approve CI" })).toBeNull();
	}}
/>

<Story
	name="CI already ran"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asReviewer, pullFetch: { pipeline: headPipeline("success") } }}
	play={async ({ canvas, canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelector(workflowRow("success"))).not.toBeNull()
		);
		await expect(canvas.queryByRole("button", { name: "Approve CI" })).toBeNull();
	}}
/>

<Story
	name="CI approval"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asReviewer, pullFetch: { pipeline: blocked } }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await expect(within(dialog).getByText("Workflow needs approval")).toBeVisible();
		await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
		await waitFor(() => expect(dialog).not.toBeVisible());
	}}
/>

<Story
	name="CI approval, older round"
	args={{
		data: pageData({
			viewerCanPush: true,
			view: { mode: "diff", version: 0, ...pullVersions[0]! }
		})
	}}
	parameters={{ auth: asReviewer, pullFetch: { pipeline: blocked } }}
	play={async ({ canvas, canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelector(workflowRow("blocked"))).not.toBeNull()
		);
		await expect(canvas.queryByRole("button", { name: "Approve CI" })).toBeNull();
	}}
/>

<Story
	name="CI approval, workflows changed"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{
		auth: asReviewer,
		pullFetch: { pipeline: blocked, dataset: workflowsChanged }
	}}
	play={async (context) => {
		await context.canvas.findByText("/ci.yml", {}, { timeout: 5000 });
		const dialog = await openApproval(context);
		await expect(within(dialog).getByText("Workflow files changed")).toBeVisible();
		for (const path of changedWorkflows) {
			await expect(within(dialog).getByText(path)).toBeVisible();
		}
	}}
/>

<Story
	name="CI approved"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asApprover, pullFetch: { pipeline: blocked } }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await userEvent.click(within(dialog).getByRole("button", { name: "Approve CI run" }));
		await waitFor(() => expect(within(dialog).getByText("CI approved")).toBeVisible());
		await userEvent.click(within(dialog).getByRole("button", { name: "Close" }));
		await waitFor(() =>
			expect(context.canvas.queryByRole("button", { name: "Approve CI" })).toBeNull()
		);
		// the commit's pipeline polls every five seconds
		await waitFor(
			() =>
				expect(context.canvasElement.querySelector(workflowRow("running"))).not.toBeNull(),
			{ timeout: 8000 }
		);
	}}
/>

<Story
	name="CI approval fails"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asApprover, pullFetch: { pipeline: blocked, refuseApproval: true } }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await userEvent.click(within(dialog).getByRole("button", { name: "Approve CI run" }));
		await waitFor(() =>
			expect(within(dialog).getByText(/the pipeline has no blocked workflow/)).toBeVisible()
		);
		await expect(within(dialog).getByRole("button", { name: "Approve CI run" })).toBeVisible();
	}}
/>

<Story
	name="Merged"
	args={{ data: pageData({ pull: { state: "completed" } }) }}
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(canvas.getAllByText("Merged").at(-1)!).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
	}}
/>

<Story
	name="Closed"
	args={{ data: pageData({ pull: { state: "closed" } }) }}
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(canvas.getAllByText("Closed").at(-1)!).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Reopen" })).toBeEnabled();
	}}
/>

<Story
	name="No versions"
	args={{ data: pageData({ pull: { versions: [] } }) }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(
			canvas.getByText("This pull request has no versions submitted yet.")
		).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Submit" })).toBeNull();
	}}
/>

<Story
	name="No versions, as author"
	args={{ data: pageData({ pull: { versions: [] } }) }}
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(
			canvas.getByText("This pull request has no versions submitted yet.")
		).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Close" })).toBeEnabled();
	}}
/>

<Story
	name="Commit range"
	args={{
		data: pageData({
			view: {
				mode: "diff",
				version: 2,
				base: pullCommits[4]!.hash,
				head: pullCommits[2]!.hash
			}
		})
	}}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		const card = await canvas.findByText("/NotificationList.svelte", {}, { timeout: 5000 });
		await expect(card).toBeVisible();
		await expect(card.parentElement).toHaveTextContent(
			/^src\/lib\/components\/notifications\s*\/NotificationList\.svelte$/
		);
		await expect(canvas.queryByText("/notifications.svelte.ts")).toBeNull();
	}}
/>

<Story
	name="Interdiff"
	args={{
		data: pageData({
			view: {
				mode: "interdiff",
				oldVersion: 1,
				version: 2,
				from: pullVersions[1]!,
				to: pullVersions[2]!,
				changeId: ""
			}
		})
	}}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.queryByRole("button", { name: "Show all changes" })).toBeNull();
	}}
/>

<Story
	name="Interdiff, one change"
	args={{
		data: pageData({
			view: {
				mode: "interdiff",
				oldVersion: 1,
				version: 2,
				from: pullVersions[1]!,
				to: pullVersions[2]!,
				changeId: pullCommits[1]!.changeId ?? ""
			}
		})
	}}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(
			canvas.getByRole("button", { name: `Show changes in ${pullCommits[1]!.shortHash}` })
		).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Show all changes" })).toBeVisible();
	}}
/>

<Story
	name="Empty diff"
	parameters={{ auth: asReviewer, pullFetch: { diff: "empty" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("No change between two revisions.")).toBeVisible();
	}}
/>

<Story
	name="Diff failed"
	parameters={{ auth: asReviewer, pullFetch: { diff: "error" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText(/knotmirror is unreachable/)).toBeVisible();
	}}
/>

<Story
	name="Versions failed"
	args={{
		data: pageData({
			pull: { versions: [] },
			view: { mode: "diff", version: 0, base: "", head: "" },
			versionsFailed: true
		})
	}}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.getByText("Could not load versions.")).toBeVisible();
		await expect(
			canvas.queryByText("This pull request has no versions submitted yet.")
		).toBeNull();
		await expect(canvas.queryByText("/notifications.svelte.ts")).toBeNull();
	}}
/>

<Story
	name="Commits failed"
	args={{ data: pageData({ commitsFailed: true }) }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.getByText("Could not load commits.")).toBeVisible();
		// the segmented tab and the kept commit list header
		await expect(canvas.getAllByText("Commits")).toHaveLength(2);
		await expect(canvas.queryByText("/notifications.svelte.ts")).toBeNull();
	}}
/>

<Story
	name="Diff loading"
	parameters={{ auth: asReviewer, pullFetch: { diff: "pending" } }}
	play={async ({ canvas }) => {
		await expect(canvas.queryByText("/notifications.svelte.ts")).toBeNull();
	}}
/>

<Story
	name="No comments"
	args={{ data: pageData({ comments: [] }) }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.getByText("No comments yet.")).toBeVisible();
	}}
/>

<Story
	name="Comments failed"
	args={{ data: pageData({ comments: [], commentsFailed: true }) }}
	parameters={{ auth: asReviewer }}
	play={async (context) => {
		const { canvas } = context;
		await expect(canvas.getByText("Could not load comments.")).toBeVisible();
		await expect(canvas.queryByText("No comments yet.")).toBeNull();
		await expect(canvas.getByTestId("reviewComment")).toBeDisabled();
		await diffRendered(context);
	}}
/>

<Story
	name="No body"
	args={{ data: pageData({ pull: { body: "" } }) }}
	parameters={{ auth: asReviewer }}
/>

<Story
	name="Subscribed"
	parameters={{ auth: asReviewer, pullFetch: { subscription: "active" } }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Unsubscribe" })).toBeEnabled()
		);
	}}
/>

<Story
	name="Subscribing"
	parameters={{
		auth: {
			...asReviewer,
			respond: (pathname: string) =>
				pathname.includes("createRecord")
					? Response.json({
							uri: `at://${pullCollaborator.did}/org.tangled.feed.subscription/3mnew`,
							cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
						})
					: new Response(null, { status: 404 })
		}
	}}
	play={async ({ canvas }) => {
		const button = await canvas.findByRole("button", { name: "Subscribe" });
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Unsubscribe" })).toBeVisible()
		);
	}}
/>

<Story
	name="Subscription unavailable"
	beforeEach={holdErrorReset}
	parameters={{ auth: asReviewer, pullFetch: { subscription: "error" } }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Subscribe" })).toHaveAttribute(
				"data-variant",
				"danger"
			)
		);
		await expect(canvas.getByRole("status")).toHaveTextContent(
			"Could not load subscription state"
		);
	}}
/>

<Story
	name="Target branch looked up once"
	beforeEach={countCalls}
	parameters={{ auth: asReviewer }}
	play={async () => {
		await waitFor(() => expect(calls.mergeCheck).toBe(1));
		await expect(calls.getRef).toBe(1);
	}}
/>

<Story
	name="Discussion closed"
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		const header = canvas.getByRole("heading", { name: "Comments" }).closest("div");
		await userEvent.click(header!.querySelector("button")!);
		await waitFor(() => expect(canvas.queryByRole("heading", { name: "Comments" })).toBeNull());
	}}
/>

<Story
	name="Narrow screen"
	globals={{ viewport: { value: "mobile1", isRotated: false } }}
	parameters={{ auth: asAuthor }}
/>

<Story
	name="Narrow screen, conflicted"
	globals={{ viewport: { value: "mobile1", isRotated: false } }}
	parameters={{ auth: asAuthor, pullFetch: { conflicted: true } }}
/>

<Story
	name="Break UI"
	args={{ dataset: "worst" } as never}
	argTypes={{
		dataset: { control: "inline-radio", options: datasetOptions.map(({ value }) => value) }
	} as never}
	parameters={{ auth: asAuthor }}
	beforeEach={installDatasetFetch}
>
	{#snippet template(args, context)}
		{@const name = ((args as { dataset?: PullDatasetName }).dataset ??
			"worst") as PullDatasetName}
		{#key name}
			<PullViewRoute data={datasetPage(name)} />
		{/key}
		<DatasetToggle storyId={context.id} arg="dataset" value={name} options={datasetOptions} />
	{/snippet}
</Story>
