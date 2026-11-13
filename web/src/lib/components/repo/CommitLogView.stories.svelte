<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent } from "storybook/test";
	import CommitLogView from "#lib/components/repo/CommitLogView.svelte";
	import { pipelines, pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	const commit = (index: number): CommitSummary => ({
		hash: `${String(index).padStart(8, "0")}56789abcdef0123456789abcdef01234567`.slice(0, 40),
		shortHash: String(index).padStart(8, "0"),
		subject: `commit number ${index}`,
		body: index === 1 ? "a longer explanation hidden behind the disclosure." : "",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when: "2026-07-28T09:00:00Z"
	});
	const commits = Array.from({ length: 12 }, (_, index) => commit(index + 1));
	const mixedAuthors = commits.map((c, index) =>
		index % 2 === 0 ? { ...c, authorDid: "did:plc:alice", authorHandle: "alice.tngl.sh" } : c
	);
	const delayed = <T,>(value: T) => new Promise<T>((done) => setTimeout(() => done(value), 1500));
	const masterLog: [author: string, subject: string, ci: boolean][] = [
		["eti", "web/components: match file names in the diff search", true],
		["eti", "web/components: leave a second ctrl+f in the finder to the browser", false],
		[
			"Lewis",
			"knot2: requestcrawl only after server is live serving, retry until accept",
			true
		],
		[
			"eti",
			"web/components: centre the pagination arrows by passing button labels only when shown",
			true
		],
		["eti", "web/ui: size dropdown menus to the viewport on open", true],
		["eti", "web/ui: clamp dropdown menus that overflow the viewport and scroll them", true],
		["eti", "web: give logos and icons intrinsic dimensions", false],
		["eti", "blog, status, jobs: preload the primary font", false],
		["eti", "web/shell: draw the mobile topbar mark inline so it follows the theme", false],
		["dawn", "web/hooks: count every request and upstream call", true],
		["dawn", "web/metrics: count requests, upstream calls and event loop lag", false],
		["dawn", "web/config: read the metrics collector from the env", false],
		["dawn", "web/otlp: push metrics to an otlp collector", false],
		["dawn", "bobbin/xrpc: let a test helper go unused in some test binaries", true],
		["dawn", "bobbin/space-sync: allow the long worker constructor", false],
		["dawn", "bobbin/search: drop a needless string copy in the handle stream", false],
		["dawn", "bobbin/query: cap and deduplicate qualifier values", true],
		["dawn", "bobbin/search: collapse repeated words in a search", false],
		[
			"dawn",
			"bobbin/search: make long filter lists cheap and leave them out of ranking",
			false
		],
		["dawn", "bobbin/search: expand prefixes only on the last few text terms", false],
		["dawn", "bobbin/search: stop running every search twice", false],
		["dawn", "bobbin/search: add search query cost benchmark", false],
		["dawn", "knotmirror/xrpc: keep a file's history fast on huge repos", true],
		["dawn", "web/repo: read file history from the mirror", false],
		["dawn", "bobbin/xrpc: test that a ref log forwards its path", false],
		["dawn", "knotmirror/xrpc: filter a ref log by path", false],
		["dawn", "bobbin/search: limit how many searches run at once", true],
		["dawn", "bobbin/search: skip a search that can't match anything", false],
		["dawn", "bobbin/xrpc: combine the language qualifiers of a search into one filter", false],
		["dawn", "nix/spindle: load the balloon driver in almalinux10 guests", true],
		["dawn", "spindle/microvm: give guests a free-page-reporting balloon", false],
		["dawn", "web/members: show add member only to owners", true],
		["dawn", "web/auth: request account management perm, only for org sessions", false],
		["dawn", "nix/spindle: back the almalinux10 rootfs with the workspace disk", true],
		["re:fi.64", "nix/spindle: fix almalinux10 images having an undersized rootfs", false],
		["Lewis", "bobbin: sync future private git repos as an indexer, poll-only for now", true],
		[
			"dawn",
			"knot2/{knot-cobs,knot-xrpc},docs: let collaborators add, change and remove label definitions",
			true
		],
		[
			"dawn",
			"web/labels: let collaborators add and delete labels from the sidebar and settings",
			false
		],
		["Aayush Naik", "web: stub cookies in the ticket redirect test's fake event", true],
		["Aayush Naik", "web: redirect issue and PR URLs to the correct ticket type", false],
		[
			"Anirudh Oppiliappan",
			"deliberi: include the issue, pull and comment text in notification emails",
			true
		],
		["Anirudh Oppiliappan", "deliberi: only skip mentions inside a single inline link", false],
		["Josh Ghiloni", "web: add .git suffix to go-import meta tag", true],
		["Pablo Collado Soto", "knot2/docs,docs: add example Nginx configuration", true],
		[
			"oppiliappan",
			'Revert "all: show commit and repo details in the profile activity panel"',
			true
		],
		["oppiliappan", 'Revert "web: profile activity chart fixups"', false],
		[
			"oppiliappan",
			'Revert "web/profile: scroll an opened activity section to the end of its card"',
			false
		],
		[
			"Anirudh Oppiliappan",
			"sqlite: set auto_vacuum once on fresh files, not per connection",
			true
		],
		["eti", "web: filter tickets by assignee and suggest the signed in account", true],
		["eti", "bobbin: filter tickets by assignee", false],
		["eti", "web/profile: list a month's recent commits in the activity panel", false],
		["oppiliappan", "web/components: load and store diff styles from a cookie", true],
		["Seongmin Lee", "web: support 'merge' style in PR merge", true],
		["Seongmin Lee", "knotmirror: support 'merge' style in mergeCommit", false],
		["james", "knot2/knot-langs: use gengo for formal language detection", true],
		["Lewis", "knot2: returning objects behind the nice new storage traits", false],
		["Lewis", "knot2: default-branch test gotta match err it actually returns", false],
		["oppiliappan", "web/tickets: remove card spacing that moved the issue body on load", true],
		["oppiliappan", "web/ui: make small buttons and toggles at least 24px wide", false],
		["oppiliappan", "web/ui: keep toolbars, controls and headers inside narrow screens", false]
	];
	const signedAuthor = {
		authorDid: "did:plc:oystercafe",
		authorHandle: "oyster.cafe",
		signature: "verified" as const
	};
	const skeletonCommits: CommitSummary[] = masterLog.map(([author, subject], index) => ({
		...commit(index + 1),
		subject,
		body: "Signed-off-by: " + author,
		authorName: author,
		authorEmail: `${author.toLowerCase().replaceAll(" ", ".")}@tangled.org`,
		when: new Date(Date.UTC(2026, 10, 13, 9) - index * 3_600_000).toISOString(),
		...(author === "Lewis" ? signedAuthor : {})
	}));
	const runs = pipelines.filter((run) => run.workflows.length > 0);
	const skeletonStatuses = Object.fromEntries(
		skeletonCommits.flatMap((c, index) =>
			masterLog[index][2] ? [[c.hash, { ...runs[index % runs.length], sha: c.hash }]] : []
		)
	);
	const onPageChange = fn();
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const firstPage = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("button", { name: "Previous page" })).toHaveAttribute(
			"aria-disabled",
			"true"
		);
		const next = canvas.getByRole("button", { name: "Next page" });
		await expect(next).not.toHaveAttribute("aria-disabled");
		await expect(canvas.getByRole("button", { name: "Page 1" })).toHaveAttribute(
			"aria-current",
			"page"
		);
		await userEvent.click(next);
		await expect(onPageChange).toHaveBeenCalledWith(2);

		await expect(canvas.getAllByRole("button", { name: /^Copy SHA / })).toHaveLength(
			commits.length
		);
		await expect(canvas.getAllByTitle("Browse repository at this commit")).toHaveLength(
			commits.length
		);

		const tree = canvas.getAllByTitle("Browse repository at this commit")[0];
		await expect(tree).toHaveAttribute("href", `/alice/tangled/tree/${commits[0].hash}`);
	};

	const middlePage = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("button", { name: "Previous page" })).not.toHaveAttribute(
			"aria-disabled"
		);
		await expect(canvas.getByRole("button", { name: "Next page" })).not.toHaveAttribute(
			"aria-disabled"
		);
		await expect(canvas.getByRole("button", { name: "Page 4" })).toHaveAttribute(
			"aria-current",
			"page"
		);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		// desktop and mobile rows each render a toggle
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(canvas.getAllByText(/a longer explanation/).length).toBeGreaterThan(0);
	};

	const emptyLog = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("No commits at main.")).toBeVisible();
		await expect(canvas.queryByRole("navigation", { name: "Pagination" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitLogView",
		component: CommitLogView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "main",
			commits,
			tagsByCommit: {
				[commits[0].hash]: ["v1.0.0"]
			},
			page: 1,
			pageCount: 5,
			onPageChange
		}
	});
</script>

<Story name="First page" play={firstPage} />
<Story
	name="Pipeline statuses"
	args={{
		pipelineStatuses: Promise.resolve(pipelinesByCommitHash(commits.map((c) => c.hash)))
	}}
/>
<Story
	name="Streamed pipeline statuses"
	args={{
		commits: mixedAuthors,
		hasCi: true,
		tagsByCommit: delayed({ [commits[0].hash]: ["v1.0.0"] }),
		pipelineStatuses: delayed(pipelinesByCommitHash(commits.map((c) => c.hash)))
	}}
/>
<Story
	name="Skeleton fixture"
	globals={{ a11y: { manual: true } }}
	args={{
		ref: "master",
		commits: skeletonCommits,
		tagsByCommit: {},
		hasCi: true,
		pipelineStatuses: Promise.resolve(skeletonStatuses)
	}}
/>
<Story name="Middle page" args={{ page: 4 }} play={middlePage} />
<Story name="Expandable body" play={bodyExpand} />
<Story name="Empty log" args={{ commits: [], pageCount: 1 }} play={emptyLog} />
