<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { DISCUSSION_WIDTH } from "#lib/components/repo/pulls/discussionWidth.ts";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import { rememberMentions } from "#lib/components/ui/mentionHistory.ts";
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
		installPullFetchMock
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
	import { serviceAuth } from "#storybook/respond.ts";
	import { replayNavigation } from "#storybook/mocks/navigation.ts";
	import type { NavigationTarget } from "$app/navigation";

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
		assignees: [] as { did: string; handle: string }[],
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
			panels: { treeOpen: false, discussionOpen: true, stickyBar: true },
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

	const privateData = (() => {
		const pushable = pageData({ viewerCanPush: true }) as unknown as { page: Promise<object> };
		const secret = { ...repo, private: true };
		return {
			...pushable,
			repo: secret,
			page: pushable.page.then((loaded) => ({ ...loaded, repo: secret }))
		} as unknown as PullViewRouteData;
	})();

	const asAuthor = { accounts: [pullAuthor] };
	const asReviewer = { accounts: [pullCollaborator] };
	const assigned = { did: "did:plc:assigned", handle: "assigned.test" };
	const bodyMention = { did: "did:plc:mentioned", handle: "mentioned.test" };
	const member = { did: "did:plc:member", handle: "member.test" };
	const familiar = { did: "did:plc:familiar", handle: "familiar.test" } as const;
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
			if (name === "mergeCheck") calls.mergeCheck++;
			if (name === "getRef" && url.searchParams.get("ref") === `refs/heads/${targetBranch}`)
				calls.getRef++;
			return mocked(input, init);
		}) as typeof fetch;
		return () => {
			window.fetch = mocked;
		};
	};

	const visible = (nodes: HTMLElement[]) => {
		const node = nodes.find((candidate) => candidate.checkVisibility());
		expect(node).toBeDefined();
		return node!;
	};

	const subscriptionItem = async (
		canvas: StoryContext<Record<string, unknown>>["canvas"],
		name: string | RegExp
	) => {
		await userEvent.click(
			await canvas.findByRole("button", { name: "More actions for this pull request" })
		);
		const item = await canvas.findByRole("menuitem", { name });
		await waitFor(() => expect(item).toBeVisible());
		return item;
	};

	const versionView = (version: number): PullView => ({
		mode: "diff",
		version,
		base,
		head: pullVersions[version]!.head
	});
	const versionTarget = (version: number) =>
		({
			url: new URL(location.href),
			params: { version: String(version) },
			route: { id: "/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]" }
		}) as unknown as NavigationTarget;

	let switchedVersion = pullVersions.length - 1;
	let switchedData = $state(pageData());
	const replayVersionSwitch = () => {
		switchedVersion = pullVersions.length - 1;
		switchedData = pageData();
		const onGoto = (event: Event) => {
			const [url] = (event as CustomEvent<[string]>).detail;
			const version = Number(url.split("/").at(-1));
			const from = versionTarget(switchedVersion);
			switchedVersion = version;
			void replayNavigation(from, versionTarget(version), () => {
				switchedData = pageData({ view: versionView(version) });
			});
		};
		window.addEventListener("storybook:goto", onGoto);
		return () => window.removeEventListener("storybook:goto", onGoto);
	};

	const userScrollTo = (top: number) => {
		window.dispatchEvent(new WheelEvent("wheel"));
		window.scrollTo({ top, behavior: "instant" });
	};
	const versionTrigger = (canvas: PlayContext["canvas"]) =>
		visible(canvas.getAllByRole("button", { name: /^v ?\d+$/ }));
	const pickVersion = async (canvas: PlayContext["canvas"], version: number) => {
		await userEvent.click(versionTrigger(canvas));
		await userEvent.click(
			await canvas.findByRole("button", { name: new RegExp(`^v${version} `) })
		);
		await waitFor(() => expect(versionTrigger(canvas)).toHaveAccessibleName(`v ${version}`));
		await userEvent.keyboard("{Escape}");
	};
	const switchKeepsScroll = async (
		canvas: PlayContext["canvas"],
		top: number,
		version: number
	) => {
		userScrollTo(top);
		const before = window.scrollY;
		await pickVersion(canvas, version);
		await new Promise((resolve) => setTimeout(resolve, 300));
		await expect(window.scrollY, `switch to v${version} from ${before}`).toBe(before);
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullViewPage",
		component: PullViewRoute,
		tags: ["autodocs"],
		args: { data },
		parameters: { layout: "fullscreen", notifications: true, auth: false },
		beforeEach: installPullFetchMock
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
	name="Signed out with stale push access"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: false, pullFetch: { pipeline: blocked } }}
	play={async (context) => {
		const { canvas } = context;
		await diffRendered(context);
		await expect(canvas.getAllByRole("link", { name: "Sign up" }).at(-1)!).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await expect(canvas.queryByRole("button", { name: /merge/i })).toBeNull();
		await expect(canvas.queryByRole("button", { name: "Approve CI" })).toBeNull();
		await expect(canvas.queryByRole("button", { name: /delete branch/i })).toBeNull();
	}}
/>

<Story
	name="As reviewer"
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await subscriptionItem(canvas, /subscribe/i);
		await userEvent.keyboard("{Escape}");
		await expect(canvas.queryByRole("button", { name: "Close" })).toBeNull();
		await expect(canvas.queryByRole("button", { name: "Resubmit" })).toBeNull();
	}}
/>

<Story
	name="Discussion mention suggestions"
	args={{
		data: pageData({ pull: { assignees: [assigned], body: `Thanks @${bodyMention.handle}` } })
	}}
	parameters={{
		auth: asAuthor,
		sveltekit_experimental: { state: { page: { data: { repo } } } }
	}}
	beforeEach={async () => {
		const historyKey = `tangled.mentionHistory.${pullAuthor.did}`;
		const saved = localStorage.getItem(historyKey);
		localStorage.removeItem(historyKey);
		await rememberMentions(pullAuthor.did, [
			{ $type: "org.tangled.markup.markdown#mentionUser", ...familiar }
		]);
		const restore = installFetch((url) => {
			if (url.pathname.endsWith("org.tangled.actor.searchActorsTypeahead")) {
				const actors =
					url.searchParams.get("q")?.toLowerCase() === "ch"
						? [{ did: "did:plc:chris", handle: "chris.test" }]
						: [];
				return Response.json({ actors });
			}
			if (url.pathname.endsWith("org.tangled.repo.listCollaborators")) {
				const since = "2026-08-16T09:00:00Z";
				return Response.json({
					items: [
						{
							subject: member.did,
							addedBy: repo.ownerDid,
							createdAt: since,
							effectiveSince: since
						}
					]
				});
			}
			if (url.pathname.endsWith("blue.microcosm.identity.resolveMiniDoc")) {
				const identifier = url.searchParams.get("identifier");
				const person = [bodyMention, member].find(
					({ did, handle }) => did === identifier || handle === identifier
				);
				if (person) return Response.json(person);
			}
		});
		return () => {
			restore();
			if (saved === null) localStorage.removeItem(historyKey);
			else localStorage.setItem(historyKey, saved);
		};
	}}
	play={async ({ canvas }) => {
		const editor = visible(await canvas.findAllByPlaceholderText("Write your comment here"));
		await userEvent.type(editor, "@");
		const list = await within(document.body).findByRole("listbox", { name: "Suggestions" });
		const suggestions = within(list);
		await waitFor(
			async () => {
				for (const { handle } of [
					pullCollaborator,
					assigned,
					bodyMention,
					familiar,
					member
				]) {
					await expect(suggestions.getByText(handle)).toBeVisible();
				}
			},
			{ timeout: 5000 }
		);
		await userEvent.type(editor, "CH");
		await expect(suggestions.queryByText(assigned.handle)).toBeNull();
		await suggestions.findByText("chris.test");
		await expect(suggestions.getAllByRole("option")[0]).toHaveTextContent(
			pullCollaborator.handle
		);
		await userEvent.keyboard("{Enter}");
		await expect(editor).toHaveValue(`@${pullCollaborator.handle} `);

		await userEvent.clear(editor);
		await userEvent.type(editor, "@CHARLE");
		await suggestions.findByText(pullCollaborator.handle);
		await userEvent.keyboard("{Enter}");
		await expect(editor).toHaveValue(`@${pullCollaborator.handle} `);
	}}
/>

<Story
	name="Private repo"
	args={{ data: privateData }}
	parameters={{ auth: asReviewer }}
	play={async ({ canvas }) => {
		await userEvent.click(
			await canvas.findByRole("button", { name: "More actions for this pull request" })
		);
		await canvas.findAllByRole("menuitem");
		await expect(canvas.queryAllByTestId("toggleSubscription")).toEqual([]);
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
	name="No assignees"
	args={{ data }}
	parameters={{ auth: false }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("opened by")).toBeVisible();
		await expect(canvas.queryByTestId("assignees")).toBeNull();
		await expect(canvas.queryByText("opened by and assigned to")).toBeNull();
	}}
/>

<Story
	name="Assigned to the author"
	args={{ data: pageData({ pull: { assignees: [pullAuthor] } }) }}
	parameters={{ auth: false }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("opened by and assigned to")).toBeVisible();
		await expect(canvas.queryByTestId("assignees")).toBeNull();
	}}
/>

<Story
	name="Assigned to a reviewer"
	args={{ data: pageData({ pull: { assignees: [pullCollaborator] } }) }}
	parameters={{ auth: false }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByTestId("assignees")).toHaveTextContent("charlie.tngl.sh");
		await expect(canvas.queryByText("opened by and assigned to")).toBeNull();
	}}
/>

<Story
	name="Conflicted"
	args={{ data: pageData({ viewerCanPush: true }) }}
	parameters={{ auth: asAuthor, pullFetch: { conflicted: true } }}
	play={async ({ canvas }) => {
		const manual = await waitFor(() =>
			visible(canvas.getAllByRole("button", { name: "Manually mark as merged" }))
		);
		await expect(manual).toBeEnabled();
		await userEvent.click(
			visible(within(manual.parentElement!).getAllByRole("button", { name: "More options" }))
		);
		const page = within(document.body);
		const rebase = await page.findByRole("menuitem", { name: /^rebase & merge/i });
		await expect(rebase).toBeDisabled();
		await expect(rebase).toHaveTextContent("Conflicts with the target branch");
		await userEvent.keyboard("{Escape}");
		// a conflicted file is a link into the diff, and the diff virtualizes its
		// cards: the click has to hand the scroller the file instead of leaving
		// the browser hunting for an element id that never exists
		await userEvent.click(
			await waitFor(() => visible(canvas.getAllByTestId("conflictsSummary")))
		);
		const conflict = await waitFor(() =>
			visible(
				canvas.getAllByTitle("src/lib/components/notifications/NotificationList.svelte")
			)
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
		let settledAt = top();
		await waitFor(
			async () => {
				await new Promise((resolve) => setTimeout(resolve, 200));
				const now = top();
				const still = now === settledAt;
				settledAt = now;
				expect(still).toBe(true);
			},
			{ timeout: 5000 }
		);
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
	name="Version switch keeps the scroll position"
	parameters={{ auth: asReviewer }}
	beforeEach={replayVersionSwitch}
	play={async ({ canvas }) => {
		await diffRendered({ canvas });
		const triggerTop = window.scrollY + versionTrigger(canvas).getBoundingClientRect().top;
		await switchKeepsScroll(canvas, 30, 1);
		await switchKeepsScroll(canvas, triggerTop - 200, 0);
		await switchKeepsScroll(canvas, triggerTop - 60, 2);
	}}
>
	{#snippet template()}
		<PullViewRoute data={switchedData} />
	{/snippet}
</Story>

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
		await expect(visible(canvas.getAllByTestId("reviewComment"))).toBeDisabled();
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
		const item = await subscriptionItem(canvas, /subscribe/i);
		await waitFor(() => expect(item).toHaveTextContent("Unsubscribe"));
		await waitFor(() => expect(item).toBeEnabled());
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
		const item = await subscriptionItem(canvas, "Subscribe");
		await waitFor(() => expect(item).toBeEnabled());
		await userEvent.click(item);
		await subscriptionItem(canvas, "Unsubscribe");
	}}
/>

<Story
	name="Subscription unavailable"
	beforeEach={holdErrorReset}
	parameters={{ auth: asReviewer, pullFetch: { subscription: "error" } }}
	play={async ({ canvas }) => {
		const item = await subscriptionItem(canvas, /subscri/i);
		await waitFor(() => expect(item).toHaveTextContent("Could not load subscription state"));
		await expect(item).toHaveClass("text-foreground-danger");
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
		await userEvent.click(canvas.getByRole("button", { name: "Hide comments" }));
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
	tags={["!test"]}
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
