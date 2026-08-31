<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import {
		base,
		bobbinUrl,
		knotMirrorUrl,
		mockPullFetch,
		pullAuthor,
		pullCollaborator,
		pullComments,
		pullCommits,
		pullHead,
		pullRkey,
		pullUri,
		pullVersions,
		repoDid,
		sourceBranch,
		sourceRepoDid,
		targetBranch,
		type PullFetchOptions
	} from "$fixtures/pull";
	import PullViewRoute from "./+page.svelte";
	import type { PullState } from "$lib/api/records";
	import type { PullView } from "$lib/api/pullRoute";
	import type { CommentView } from "$lib/components/comment/comments";
	import type { PullCiApproval } from "$lib/components/repo/pulls/PullApproveCi.svelte";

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
		defaultBranch: Promise.resolve("main")
	};

	const body = `Notifications land in the sidebar, and a visit marks them read.

- \`markEntityVisited\` moves onto the notification store
- the unread toggle is gone; the list is always chronological
- mentions fan out through deliberi

Depends on the hydrant filter change, so this is stacked on \`sv-fe\`.`;
	const bodyHtml = `<p>Notifications land in the sidebar, and a visit marks them read.</p>
<ul>
<li><code>markEntityVisited</code> moves onto the notification store</li>
<li>the unread toggle is gone; the list is always chronological</li>
<li>mentions fan out through deliberi</li>
</ul>
<p>Depends on the hydrant filter change, so this is stacked on <code>sv-fe</code>.</p>`;

	const pull = {
		uri: pullUri,
		cid: "bafyreib2rxk3rh6kzwq6yhkp6bd4vjxj3xj2xj2xj2xj2xj2xj2xj2xj2",
		rkey: pullRkey,
		title: "web: wire up notifs ui",
		body,
		// the record allows an unrendered body, which the "No body" story leans on
		bodyHtml: bodyHtml as string | null,
		state: "open" as PullState,
		createdAt: "2026-08-16T09:00:00Z",
		targetBranch,
		author: pullAuthor,
		repo: {
			did: repoDid,
			slug: "core",
			createdAt: "2025-01-01T00:00:00Z",
			owner: { did: repo.ownerDid, handle: repo.ownerHandle }
		},
		source: {
			branch: sourceBranch,
			repo: {
				did: sourceRepoDid,
				slug: "core",
				createdAt: "2026-01-01T00:00:00Z",
				owner: { did: "did:plc:alice", handle: "alice.pds.tngl.boltless.dev" }
			}
		},
		versions: pullVersions
	};

	// the newest version, whole: what /pulls/<aturi>/latest lands on
	const latest: PullView = {
		mode: "diff",
		version: pullVersions.length - 1,
		base,
		head: pullHead
	};

	interface Overrides {
		pull?: Partial<typeof pull>;
		view?: PullView;
		comments?: CommentView[];
		viewerCanPush?: boolean;
		ci?: PullCiApproval;
	}

	const pageData = ({
		pull: pullOver,
		view = latest,
		comments = pullComments,
		viewerCanPush = false,
		ci
	}: Overrides = {}) => {
		const loaded = {
			publicConfig: { bobbinUrl, knotMirrorUrl },
			counts: { stars: 128, issues: 12, pulls: 7, forks: 19 },
			viewerCanPush: Promise.resolve(viewerCanPush),
			repo,
			uri: pullUri,
			sourceRepoDid,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			pull: { ...pull, ...pullOver },
			commits: pullCommits,
			comments,
			view,
			ci
		};
		return { ...loaded, page: Promise.resolve(loaded) } as unknown as PullViewRouteData;
	};

	const data = pageData();

	// signing in as the pull's author unlocks the edit, close, merge and resubmit
	// paths; anyone else only gets to comment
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

	// a card's text is fetched only once it nears the viewport, so scrolling to it
	// is what exercises the whole diff pipeline: payload, then the two blob reads
	const diffRendered = async ({ canvas }: PlayContext) => {
		const card = await canvas.findByText("src/lib/notifications.svelte.ts");
		card.scrollIntoView();
		await waitFor(
			() => expect(card.closest("details")?.querySelector("diffs-container")).not.toBeNull(),
			{ timeout: 5000 }
		);
	};

	// the spindle read the load will eventually make: no run yet, and nothing under
	// .tangled/workflows touched by this round
	const ciReady = (over: Partial<PullCiApproval> = {}): PullCiApproval => ({
		hasPipeline: false,
		changedWorkflows: [],
		approve: () => Promise.resolve(),
		...over
	});

	const changedWorkflows = [".tangled/workflows/ci.yml", ".tangled/workflows/release.yml"];

	// opens the confirmation and hands back the dialog, which lives on <body> rather
	// than in the story canvas
	const openApproval = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: "Approve CI" }));
		const dialog = within(document.body).getByRole("dialog");
		// the panel fades in, and an opacity-0 node doesn't count as visible yet
		await waitFor(() => expect(dialog).toBeVisible());
		return dialog;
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

<Story name="Skeleton fixture" parameters={{ auth: false }} />

<Story
	name="Pending"
	args={{ data: { ...data, page: new Promise(() => {}) } }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector(".bone-pulse")).not.toBeNull();
	}}
/>

<!-- signed out: the diff and the discussion read, nothing acts -->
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

<!-- a reviewer: comment and subscribe, no state changes -->
<Story
	name="As reviewer"
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("button", { name: /subscribe/i })).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await expect(canvas.queryByRole("button", { name: "Resubmit" })).toBeNull();
	}}
/>

<!-- the author: close, merge, and a Resubmit that stays parked while the source
     branch tip is the version already submitted -->
<Story
	name="As author"
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("button", { name: "Close" })).toBeEnabled();
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Resubmit" })).toBeDisabled()
		);
		await expect(canvas.getByRole("button", { name: /merge \(rebase\)/i })).toBeEnabled();
	}}
/>

<!-- the source branch moved past the newest version, so Resubmit arms -->
<Story
	name="Resubmittable"
	parameters={{
		auth: asAuthor,
		pullFetch: { sourceHead: "a".repeat(40) }
	}}
	play={async ({ canvas }) => {
		await waitFor(() => expect(canvas.getByRole("button", { name: "Resubmit" })).toBeEnabled());
	}}
/>

<!-- the merge check found conflicts: the rebase merge is barred, marking it
     merged by hand is not -->
<Story
	name="Conflicted"
	parameters={{ auth: asAuthor, pullFetch: { conflicted: true } }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /merge \(rebase\)/i })).toBeDisabled()
		);
	}}
/>

<!-- push access on a spindled repo arms the CI approval for this fork-based round -->
<Story
	name="With push access"
	args={{ data: pageData({ viewerCanPush: true, ci: ciReady() }) }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByRole("button", { name: "Approve CI" })).toBeEnabled();
	}}
/>

<!-- push access, but the spindle already ran this round: nothing left to approve -->
<Story
	name="CI already ran"
	args={{ data: pageData({ viewerCanPush: true, ci: ciReady({ hasPipeline: true }) }) }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /subscribe/i })).toBeEnabled()
		);
		await expect(canvas.queryByRole("button", { name: "Approve CI" })).toBeNull();
	}}
/>

<!-- the plain approval: a fork's patch needs a vouch before it runs -->
<Story
	name="CI approval"
	args={{ data: pageData({ viewerCanPush: true, ci: ciReady() }) }}
	parameters={{ auth: asReviewer }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await expect(within(dialog).getByText("Workflow needs approval")).toBeVisible();
		await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
		await waitFor(() => expect(dialog).not.toBeVisible());
	}}
/>

<!-- the round edits its own workflows, so the confirmation names every file -->
<Story
	name="CI approval, workflows changed"
	args={{ data: pageData({ viewerCanPush: true, ci: ciReady({ changedWorkflows }) }) }}
	parameters={{ auth: asReviewer }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await expect(within(dialog).getByText("Workflow files changed")).toBeVisible();
		for (const path of changedWorkflows) {
			await expect(within(dialog).getByText(path)).toBeVisible();
		}
	}}
/>

<!-- approved: the button retires and the dialog confirms the run is queued -->
<Story
	name="CI approved"
	args={{ data: pageData({ viewerCanPush: true, ci: ciReady() }) }}
	parameters={{ auth: asReviewer }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await userEvent.click(within(dialog).getByRole("button", { name: "Approve" }));
		await waitFor(() => expect(within(dialog).getByText("CI approved")).toBeVisible());
		await userEvent.click(within(dialog).getByRole("button", { name: "Done" }));
		await waitFor(() =>
			expect(context.canvas.queryByRole("button", { name: "Approve CI" })).toBeNull()
		);
	}}
/>

<!-- the spindle refused: the dialog holds open with the reason -->
<Story
	name="CI approval fails"
	args={{
		data: pageData({
			viewerCanPush: true,
			ci: ciReady({
				approve: () => Promise.reject(new Error("spindle rejected the trigger"))
			})
		})
	}}
	parameters={{ auth: asReviewer }}
	play={async (context) => {
		const dialog = await openApproval(context);
		await userEvent.click(within(dialog).getByRole("button", { name: "Approve" }));
		await waitFor(() =>
			expect(within(dialog).getByText("spindle rejected the trigger")).toBeVisible()
		);
		await expect(within(dialog).getByRole("button", { name: "Approve" })).toBeVisible();
	}}
/>

<Story
	name="Merged"
	args={{ data: pageData({ pull: { state: "merged" } }) }}
	parameters={{ auth: asAuthor }}
	play={async ({ canvas }) => {
		await expect(canvas.getAllByText("Merged").at(-1)!).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await expect(canvas.getByRole("button", { name: "Delete Branch" })).toBeVisible();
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

<!-- a pull record with no submission yet: no commits, no diff -->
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
	parameters={{ auth: asAuthor, pullFetch: { sourceHead: "a".repeat(40) } }}
	play={async ({ canvas }) => {
		await waitFor(() => expect(canvas.getByRole("button", { name: "Submit" })).toBeEnabled());
	}}
/>

<!-- the range narrowed to three commits: the commit rows dim outside it, the
     diff answers with only the files those commits touched, and the discussion
     hides comments pinned to a commit that fell out -->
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
		await expect(
			await canvas.findByText("src/lib/components/notifications/NotificationList.svelte")
		).toBeVisible();
		await expect(canvas.queryByText("src/lib/notifications.svelte.ts")).toBeNull();
	}}
/>

<!-- v1..v2: the commit list turns into the change-id list and the diff becomes
     an interdiff -->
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
		await expect(canvas.getByText("Interdiff")).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Show all changes" })).toBeVisible();
	}}
/>

<!-- the same interdiff, narrowed to the one commit carrying a change id -->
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
	}}
/>

<!-- both sides of the range resolve to the same tree -->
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
		await expect(await canvas.findByText(/gitmirror is unreachable/)).toBeVisible();
	}}
/>

<Story
	name="Diff loading"
	parameters={{ auth: asReviewer, pullFetch: { diff: "pending" } }}
	play={async ({ canvas }) => {
		await expect(canvas.queryByText("src/lib/notifications.svelte.ts")).toBeNull();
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

<!-- an empty body: the ticket falls back to its title alone -->
<Story
	name="No body"
	args={{ data: pageData({ pull: { body: "", bodyHtml: null } }) }}
	parameters={{ auth: asReviewer }}
/>

<!-- already subscribed, so the bell offers to drop the subscription -->
<Story
	name="Subscribed"
	parameters={{ auth: asReviewer, pullFetch: { subscription: "active" } }}
	play={async ({ canvas }) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Unsubscribe" })).toBeEnabled()
		);
	}}
/>

<!-- subscribing: the button spins, then settles on Unsubscribe -->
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

<!-- the subscription lookup failed, so the toggle stays put and says so -->
<Story
	name="Subscription unavailable"
	parameters={{ auth: asReviewer, pullFetch: { subscription: "error" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("Could not load subscription state")).toBeVisible();
	}}
/>

<!-- closing the discussion hands the diff the full width and leaves a button to
     bring it back -->
<Story
	name="Discussion closed"
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		// the panel's close control is icon-only, so it is reached through its header
		const header = canvas.getByRole("heading", { name: "Comments" }).closest("div");
		await userEvent.click(header!.querySelector("button")!);
		await expect(canvas.queryByRole("heading", { name: "Comments" })).toBeNull();
	}}
/>
