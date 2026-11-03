import { activityDate } from "#storybook/activityDate.ts";
import type {
	ActivityCommitRepo,
	ActivityIssue,
	ActivityPull,
	ActivityRepo,
	ActivityRepoRef,
	ProfileActivityData
} from "#lib/components/profile/types.ts";

const owners = [
	{
		ownerDid: "did:plc:aleksandra",
		ownerHandle: "aleksandra-wisniewska-kowalczyk.northwind-industries-holdings.example.com"
	},
	{ ownerDid: "did:plc:jo", ownerHandle: "jo.tngl.sh" },
	{
		ownerDid: "did:plc:7x3n2kq4yzm5w6v8r9t0abcd",
		ownerHandle: "did:plc:7x3n2kq4yzm5w6v8r9t0abcd"
	},
	{ ownerDid: "did:plc:tangled", ownerHandle: "tangled.org" },
	{ ownerDid: "did:plc:nguyen", ownerHandle: "nguyễn-thị-minh-khai.bsky.social" }
];

const repoNames = [
	"core",
	"x",
	"infrastructure-terraform-modules-for-multi-region-failover-and-disaster-recovery",
	"2026.11-hackweek",
	"my_dotfiles.v2",
	"knot",
	"spindle-runner-arm64-cross-compilation-toolchain",
	"a",
	"lexicon-viewer",
	"blog"
];

const repoRef = (index: number): ActivityRepoRef => {
	const owner = owners[index % owners.length];
	const name = repoNames[Math.floor(index / owners.length) % repoNames.length];
	return {
		repoDid: `did:plc:worst-${index}`,
		...owner,
		name: index < 50 ? name : `${name}-${index}`
	};
};

const ticketTitles = [
	"Knot mirror silently drops every ref under refs/heads/release/* after a force push from a shallow clone, and the web view keeps showing the stale branch list until the cache is purged by hand",
	"?",
	"🚀🚀🚀 Ship it",
	"Lỗi hiển thị tiếng Việt có dấu trong tiêu đề của vấn đề",
	"fix(knot): don't drop refs/heads/release/2026.11 on force-push",
	"**Bold** title with <script>alert(1)</script> & an &amp; entity",
	"إصلاح عرض المخطط على الشاشات الصغيرة",
	"https://tangled.org/tangled.org/core/issues/4578#comment-3lk2zq7wmd22a",
	"Pipeline logs truncate on reconnect",
	"Ａ全角タイトルとカタカナのテスト"
];

const commitRepos = (monthsAgo: number, total: number, count: number): ActivityCommitRepo[] => {
	if (total === 0 || count === 0) return [];
	const weights = Array.from({ length: count }, (_, index) => 1 / (index + 1));
	const sum = weights.reduce((acc, weight) => acc + weight, 0);
	const counts = weights.map((weight) => Math.max(1, Math.floor((weight / sum) * total)));
	counts[0] += total - counts.reduce((acc, value) => acc + value, 0);
	return counts.map((commits, index) => ({
		repo: repoRef(index + monthsAgo * 3),
		commits,
		recent: []
	}));
};

const issues = (monthsAgo: number, count: number, spread: number): ActivityIssue[] =>
	Array.from({ length: count }, (_, index) => {
		const number = monthsAgo * 1000 + index + 1;
		return {
			uri: `at://did:plc:aleksandra/sh.tangled.repo.issue/${number}`,
			rkey: `${number}`,
			title: ticketTitles[index % ticketTitles.length],
			state: index % 4 === 1 ? "closed" : "open",
			repo: repoRef((index % spread) + monthsAgo),
			createdAt: activityDate(monthsAgo, index)
		};
	});

const pulls = (monthsAgo: number, count: number, spread: number): ActivityPull[] =>
	Array.from({ length: count }, (_, index) => {
		const number = monthsAgo * 1000 + 500 + index;
		return {
			uri: `at://did:plc:aleksandra/sh.tangled.repo.pull/${number}`,
			rkey: `${number}`,
			title: ticketTitles[(index + 3) % ticketTitles.length],
			state: index % 5 === 4 ? "closed" : index % 3 === 0 ? "open" : "merged",
			repo: repoRef((index * 7) % spread),
			createdAt: activityDate(monthsAgo, index + 1)
		};
	});

const newRepos = (monthsAgo: number, count: number): ActivityRepo[] =>
	Array.from({ length: count }, (_, index) => {
		const ref = repoRef(index * 3 + 1);
		const forked = index % 2 === 1;
		return {
			...ref,
			repoDid: `did:plc:new-${monthsAgo}-${index}`,
			forked,
			...(forked ? { forkedFrom: repoRef(index + 2) } : {}),
			createdAt: activityDate(monthsAgo, index)
		};
	});

const month = (
	monthsAgo: number,
	shape: {
		commits: number;
		commitRepos: number;
		repos: number;
		issues: number;
		pulls: number;
		spread: number;
	}
) => ({
	monthsAgo,
	commits: shape.commits,
	commitRepos: commitRepos(monthsAgo, shape.commits, shape.commitRepos),
	repos: newRepos(monthsAgo, shape.repos),
	issues: issues(monthsAgo, shape.issues, shape.spread),
	pulls: pulls(monthsAgo, shape.pulls, shape.spread)
});

export const worstCaseActivity: ProfileActivityData = {
	months: [
		month(5, { commits: 1, commitRepos: 1, repos: 1, issues: 1, pulls: 1, spread: 1 }),
		month(4, { commits: 0, commitRepos: 0, repos: 0, issues: 2, pulls: 0, spread: 2 }),
		month(3, { commits: 48_213, commitRepos: 60, repos: 0, issues: 0, pulls: 0, spread: 1 }),
		month(2, { commits: 12, commitRepos: 2, repos: 6, issues: 180, pulls: 0, spread: 25 }),
		month(1, { commits: 1_204, commitRepos: 40, repos: 0, issues: 0, pulls: 320, spread: 40 }),
		month(0, {
			commits: 9_999,
			commitRepos: 24,
			repos: 40,
			issues: 120,
			pulls: 160,
			spread: 30
		})
	],
	truncated: true
};
