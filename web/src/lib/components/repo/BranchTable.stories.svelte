<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import BranchTable from "#lib/components/repo/BranchTable.svelte";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	const branches: BranchSummary[] = [
		{
			name: "main",
			hash: "0123456789abcdef0123456789abcdef01234567",
			when: "2026-07-28T09:00:00Z",
			isDefault: true,
			message: "merge pull request #42\n\na longer body nobody reads"
		},
		{
			name: "feature/storybook",
			hash: "abcdef0123456789abcdef0123456789abcdef01",
			when: "2026-07-27T09:00:00Z",
			isDefault: false,
			message: "add stories for everything"
		}
	];
	const refs: [name: string, subject: string][] = [
		["master", "web/components: match file names in the diff search"],
		["eti/ticket-events", "web/components: fade the thread line under the last issue event"],
		["sl/knot-v1.21", "plan"],
		["sl/knot-cob2", "nix: codegen"],
		[
			"icy/wsmsqz",
			"workflow,spindle,knot2: let one file hold several workflows under a workflows key"
		],
		["priv-data", "knotmirror: send knot notices to every instance of a service"],
		[
			"lt/web-longer-rec-timeout-hack",
			"web: longer timeout for yet-to-be-bobbin-ingested records"
		],
		["eti/skullet", "web/repo: check that repo metadata stays on one row, not its line height"],
		["eti/profile-activity-2", "web/profile: add worst-case activity fixtures"],
		["op/uzzqzvsoyqkz", "web/scripts: add live-poke to drive live updates locally"],
		[
			"dwn/collab-labeldef",
			"knot2/{knot-cobs,knot-xrpc},docs: let collaborators add, change and remove label definitions"
		],
		[
			"eti/activity-commits",
			"web/profile: list a month's recent commits in the activity panel"
		],
		["op/qztrxtrspqyz", "web/components: load and store diff styles from a cookie"],
		["op/qloluuttpxur", "web/tickets: remove card spacing that moved the issue body on load"],
		["lt/blog-we-rewrote-our-git-server", "blog: we rewrote our git server"],
		["op/vlpyxsyslytq", "web: manual runs dialog"],
		["op/mvlsxtlnpnqo", "web: add delegationDid to account selector in repo fork form"],
		["eti/repo-page-width", "web: cap every page at 80rem on desktops, keep laptop widths"],
		["op/tlrrlnvttsku", "web: profile activity chart fixups"],
		["sl/novxvwsplpro", "wip: blog: migrating-user-data"],
		["op/upqszzkkttwx", "web/commits: show verified signatures as a green sha chip"],
		["sl/web/pr-comments", "web: PullViewPage: detailed discussion filter"],
		["sl/merge-merge", "web: support 'merge' style in PR merge"],
		[
			"eti/assignee-filter",
			"web: filter tickets by assignee and suggest the signed in account"
		],
		["eti/profile-activity", "web/profile: stop sweeping the line when hovering a data point"],
		["sl/web/clamp-tree", "web: clamp long file list in RepoIndexView"],
		["dwn/fixies", "knot2/pack: load every pack index before counting threads share the store"],
		["op/mppvswrwourq", "sitesd: accept padded base64 in refs records"],
		["op/polppvulopym", "knot2: make ssh_max_inflight_per_peer configurable"],
		["sl/sweep", "knot2: sweep collaboration policy"],
		[
			"dwn/spindle-attic",
			"spindle/config,nix/modules,docs: give users 5 GiB of cache storage by default"
		],
		["dwn/better-ci", ".tangled/workflows: lint every rust crate, not only knot's"],
		["sl/sh-org", "good stuffs"],
		["op/xwtrpqtlrzwn", "docs: add recipe for uploading artifacts"],
		["dwn/better-ci-rust", "exp: run only the rust workflows on this branch"],
		["dwn/better-ci-web", "exp: only run web.yml on dwn/better-ci-web"],
		[
			"dwn/better-ci-go",
			"exp: only run test.yml and fmt.yml on this branch and print disk usage"
		],
		[
			"eti/tqkvotwnlnzm",
			"web/profile: show profile activity as a chart or a punchcard of days"
		],
		["sl/knot/sweep-patch-tips", "knot2: sweep to keep PR tips"],
		[
			"sl/web/with-source-repo",
			"web: (temp) try PR version's source repository first, fallback to target"
		],
		["sl/tmp-lexicons", "lexicons: throwaway commit holding stable lexicons"],
		["dwn/org-names-format-patch", "nix: regenerate Cargo.nix"],
		["op/zpznxmqwxkvy", "web: (experimental) try pierre highlights"],
		["icy/towwop", "web: (experimental) try pierre highlights"]
	];
	const skeletonBranches: BranchSummary[] = Array.from({ length: 100 }, (_, index) => {
		const [name, subject] = refs[index % refs.length];
		return {
			name: index < refs.length ? name : `${name}-${Math.floor(index / refs.length)}`,
			hash: `${String(index).padStart(8, "0")}abcdef0123456789abcdef0123456789`.slice(0, 40),
			when: new Date(Date.UTC(2026, 10, 13, 9) - index * 4 * 3_600_000).toISOString(),
			isDefault: index === 0,
			message: `${subject}\n\nSigned-off-by: tangled`
		};
	});

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const rowsLinkOut = async ({ canvas }: PlayContext) => {
		const treeLinks = canvas.getAllByRole("link", { name: "main" });
		await expect(treeLinks[0]).toHaveAttribute("href", "/alice/tangled/tree/main");
		// the branch name is the row's one link, the hash is plain text
		await expect(canvas.queryByRole("link", { name: "01234567" })).toBeNull();
		await expect(canvas.getAllByText("01234567")[0]).toBeInTheDocument();
		await expect(canvas.getByText("merge pull request #42")).toBeInTheDocument();
		await expect(canvas.queryByText(/a longer body/)).toBeNull();
		await expect(canvas.getAllByText("Default")).toHaveLength(1);
		await expect(canvas.getByRole("heading", { name: "Branches" })).toBeVisible();
	};

	const empty = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("This repository has no branches.")).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Repo/BranchTable",
		component: BranchTable,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			branches
		}
	});
</script>

<Story name="Branches" play={rowsLinkOut} />
<Story name="Skeleton fixture" args={{ branches: skeletonBranches }} />
<Story name="Empty" args={{ branches: [] }} play={empty} />
