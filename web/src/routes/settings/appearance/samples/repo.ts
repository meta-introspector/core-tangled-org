import type { ComponentProps } from "svelte";
import type { TimelineItem } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";
import type { RepoViewBasic } from "#lib/api/lexicons/types/org/tangled/repo/defs.ts";
import { NO_ACCESS } from "#lib/api/access.ts";
import { toLanguageSlices } from "#lib/api/repoIndex.ts";
import type ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
import type OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
import type RepoFrame from "#lib/components/repo/RepoFrame.svelte";
import type { RepoHeaderInfo, TreeEntrySummary } from "#lib/components/repo/types.ts";
import type RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
import { toRepoCard } from "#lib/components/timeline/mappers.ts";
import type TimelineView from "#lib/components/timeline/TimelineView.svelte";

const ownerDid = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const description = "A tiny greeting library.";
const ref = "main";

export const repo = {
	uri: `at://${ownerDid}/sh.tangled.repo/hello`,
	rkey: "hello",
	name: "hello",
	ownerDid,
	ownerHandle: "garden.example",
	repoDid: "did:plc:cccccccccccccccccccccccc",
	knot: "knot.garden.example",
	createdAt: "2026-10-01T12:00:00Z",
	description,
	displayDescription: { text: description, html: description },
	topics: ["typescript", "greetings"],
	git: { defaultBranch: ref, isEmpty: false, languages: [{ name: "TypeScript", size: 414 }] }
} as const satisfies RepoHeaderInfo;

const hash = "33b76229daa25c12c34441a651d5b3b48729135d";
const when = "2026-10-04T12:00:00Z";
const subject = "Greet someone by name";
const tag = "v0.1.0";
const entry = (name: string, kind: TreeEntrySummary["kind"], size: number): TreeEntrySummary => ({
	name,
	kind,
	size,
	lastCommitHash: hash,
	lastCommitWhen: when,
	lastCommitMessage: subject
});

export const index = {
	ref,
	importStatus: null,
	languages: toLanguageSlices(repo.git.languages),
	content: {
		ref,
		availability: "ok",
		refs: { branches: [ref], tags: [tag] },
		files: [
			entry("src", "directory", 0),
			entry("package.json", "file", 87),
			entry("README.md", "file", 156)
		],
		readme: {
			filename: "README.md",
			contents:
				'# hello\n\nGreet someone by name in a single line. No dependencies.\n\n```ts\ngreet("Fern") // Hello, Fern!\n```\n\n[Preview greeting in a dialog](#greeting-example)'
		},
		commits: [
			{
				hash,
				shortHash: hash.slice(0, 7),
				when,
				subject,
				body: "",
				authorName: "Garden",
				authorEmail: "fern@garden.example",
				authorDid: ownerDid,
				authorHandle: repo.ownerHandle
			}
		],
		branches: [{ name: ref, hash, isDefault: true, when, message: subject }],
		tags: [{ name: tag, commitHash: hash, when }],
		tagsByCommit: { [hash]: [tag] },
		totalCommits: 1,
		totalBranches: 1,
		totalTags: 1
	}
} satisfies ComponentProps<typeof RepoIndexView>["data"];

export const fern = { did: "did:plc:ffffffffffffffffffffffff", handle: "fern.example" } as const;
export const moss = { did: "did:plc:mmmmmmmmmmmmmmmmmmmmmmmm", handle: "moss.example" } as const;
export const counts = { stars: 7, issues: 1, pulls: 1, forks: 0 };

export const frame = {
	repo,
	counts,
	viewerStarRkey: null,
	viewerSubscriptionRkey: null,
	source: null,
	knotInfo: { needsUpgrade: null },
	access: NO_ACCESS
} satisfies Partial<ComponentProps<typeof RepoFrame>>;

const identity = { did: repo.ownerDid, handle: repo.ownerHandle };
const language = repo.git.languages[0].name;
const recent = index.content.commits.map(({ hash, subject }) => ({ sha: hash, subject }));

export const profile = {
	identity,
	profile: {
		$type: "org.tangled.actor.profile",
		description: "Growing small libraries for everyday use.",
		pronouns: "she/her"
	},
	loadedCounts: { repos: 1, stars: 3, strings: 0, followers: 8, following: 5, vouches: 0 },
	notJoined: false,
	bobbinUrl: "https://bobbin.invalid",
	activeTab: "overview"
} satisfies Omit<ComponentProps<typeof ProfileChrome>, "content">;

export const overview = {
	handle: identity.handle,
	actor: identity.handle,
	pinned: [{ ...repo, language, stars: counts.stars }],
	activity: {
		months: [
			{
				monthsAgo: 0,
				commits: 1,
				commitRepoCount: 1,
				commitRepos: [{ repo, commits: 1, recent }],
				repos: [{ ...repo, forked: false }],
				issues: [],
				pulls: []
			}
		],
		truncated: false
	}
} satisfies ComponentProps<typeof OverviewTab>;

const hello: RepoViewBasic = {
	did: repo.repoDid,
	owner: identity,
	slug: repo.name,
	description: repo.description,
	createdAt: repo.createdAt,
	starCount: counts.stars,
	openIssueCount: counts.issues,
	openPullCount: counts.pulls,
	primaryLanguage: language
};

export function timeline(): ComponentProps<typeof TimelineView> {
	const hoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
	const feed: TimelineItem[] = [
		{
			eventAt: hoursAgo(2),
			event: {
				$type: "org.tangled.feed.getTimeline#starEvent",
				uri: `at://${fern.did}/org.tangled.feed.star/hello`,
				cid: "bafyreifvx6m54gazx745fzaulomvglm4eecqexj5mdwbpzslydfuxanxkm",
				actor: fern,
				repo: hello
			}
		},
		{
			eventAt: hoursAgo(24),
			event: {
				$type: "org.tangled.feed.getTimeline#followEvent",
				uri: `at://${moss.did}/org.tangled.graph.follow/fern`,
				cid: "bafyreifyuc2tw4uwsce6krkoflylc5l2or7tnktyngoqnmryzxvv225z54",
				actor: moss,
				subject: { ...fern, followersCount: 14, followsCount: 8 }
			}
		}
	];
	const recentRepo = { ownerHandle: repo.ownerHandle, repoName: repo.name };
	return {
		feed,
		trending: [toRepoCard(hello)],
		recentItems: [
			{
				...recentRepo,
				kind: "pull",
				rkey: "43",
				title: "Default empty names to world",
				state: "open",
				visited: hoursAgo(1)
			},
			{
				...recentRepo,
				kind: "issue",
				rkey: "42",
				title: "Empty names leave a dangling comma",
				open: true,
				visited: hoursAgo(2)
			},
			{
				kind: "repo",
				ownerHandle: repo.ownerHandle,
				ownerDid: repo.ownerDid,
				name: repo.name,
				visited: hoursAgo(3)
			}
		],
		basePath: "/"
	};
}
