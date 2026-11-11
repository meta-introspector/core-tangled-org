import type { Did, Handle } from "@atcute/lexicons/syntax";
import type {
	ActivityCommitRepo,
	ActivityIssue,
	ActivityPull,
	ActivityRepo,
	ActivityRepoRef,
	ProfileActivityData,
	ProfileActivityMonth
} from "#lib/components/profile/types.ts";

const worstCaseIdentity = {
	did: "did:plc:ewvi7nxzyoun6zhxrhs64oiz",
	handle: "aleksandra-wisniewska-kowalczyk.northwind-industries-holdings.example.com"
} satisfies { did: Did; handle: Handle };
const sparseIdentity = {
	did: "did:plc:jo",
	handle: "jo.example.com"
} satisfies { did: Did; handle: Handle };

const monorepo: ActivityRepoRef = {
	repoDid: "did:plc:worst-monorepo",
	ownerDid: worstCaseIdentity.did,
	ownerHandle: worstCaseIdentity.handle,
	name: "northwind-industries-holdings-platform-monorepo"
};
const tiny: ActivityRepoRef = {
	repoDid: "did:plc:worst-tiny",
	ownerDid: sparseIdentity.did,
	ownerHandle: sparseIdentity.handle,
	name: "x"
};
const german: ActivityRepoRef = {
	repoDid: "did:plc:worst-german",
	ownerDid: "did:plc:bartholomew",
	ownerHandle: "bartholomew-fitzgerald.bsky.social",
	name: "Benachrichtigungseinstellungen-Synchronisierung"
};

const sha = (seed: number) =>
	Array.from({ length: 40 }, (_, n) => "0123456789abcdef"[(seed * 7 + n * 13) % 16]).join("");

const dayIn = (monthsAgo: number, day: number) => {
	const now = new Date();
	return new Date(
		Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - monthsAgo, day, 9)
	).toISOString();
};

const issue = (
	monthsAgo: number,
	n: number,
	repo: ActivityRepoRef,
	title: string,
	fields: Partial<ActivityIssue> = {}
): ActivityIssue => ({
	uri: `at://${worstCaseIdentity.did}/sh.tangled.repo.issue/3mwi${monthsAgo}${n}`,
	rkey: `3mwi${monthsAgo}${n}`,
	title,
	state: "open",
	repo,
	commentCount: 0,
	createdAt: dayIn(monthsAgo, 1 + (n % 27)),
	...fields
});

const pull = (
	monthsAgo: number,
	n: number,
	repo: ActivityRepoRef,
	title: string,
	fields: Partial<ActivityPull> = {}
): ActivityPull => ({
	uri: `at://${worstCaseIdentity.did}/sh.tangled.repo.pull/3mwp${monthsAgo}${n}`,
	rkey: `3mwp${monthsAgo}${n}`,
	title,
	state: "completed",
	repo,
	commentCount: 0,
	createdAt: dayIn(monthsAgo, 1 + (n % 27)),
	...fields
});

const emptyMonth = (monthsAgo: number): ProfileActivityMonth => ({
	monthsAgo,
	commits: 0,
	commitRepoCount: 0,
	commitRepos: [],
	repos: [],
	issues: [],
	pulls: []
});

const worstCurrent: ProfileActivityMonth = {
	monthsAgo: 0,
	commits: 12_847,
	commitRepoCount: 14,
	commitRepos: [
		{
			repo: monorepo,
			commits: 12_845,
			recent: [
				{
					sha: sha(1),
					subject:
						'Revert "Revert "Merge branch \'aleksandra/PLAT-1284-benachrichtigungseinstellungen-synchronisierung-for-workspace-members\' into main""'
				},
				{
					sha: sha(2),
					subject:
						"chore(deps): bump @northwind/platform-integrations-notifications from 12.4.1-beta.3 to 12.4.1-beta.4 in /packages/web/apps/admin-console"
				},
				{ sha: sha(3), subject: "wip" },
				{
					sha: sha(4),
					subject:
						"Fix https://northwind-industries-holdings.example.com/api/v2/workspaces/1284/members?include=roles returning 500"
				},
				{ sha: sha(5), subject: "🐛 fix: グループ設定の通知が二重に送信される問題を修正" }
			]
		},
		{ repo: tiny, commits: 1, recent: [] },
		{
			repo: german,
			commits: 1,
			recent: [{ sha: sha(6), subject: "תיקון: הודעות כפולות בהגדרות הקבוצה" }]
		}
	],
	repos: [
		{
			...monorepo,
			forked: true,
			description:
				"Fork of the platform monorepo. Docs: https://example.com/workspaces/northwind/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments"
		},
		{ ...tiny, forked: false },
		{ ...german, forked: false, description: "<b>not bold</b> &amp; **not markdown**" }
	],
	issues: [
		issue(
			0,
			0,
			monorepo,
			"Pipeline logs truncate on reconnect when the spindle runner restarts during a long-running nix build step (regression since v1.4.2)",
			{ commentCount: 1284 }
		),
		issue(
			0,
			1,
			monorepo,
			"Crash on https://northwind-industries-holdings.example.com/api/v2/workspaces/1284/members?include=roles",
			{ state: "completed", commentCount: 1 }
		),
		issue(0, 2, tiny, "?", { state: "closed" }),
		issue(
			0,
			3,
			german,
			"🐛 Benachrichtigungseinstellungen werden nach dem Synchronisieren zurückgesetzt"
		),
		issue(0, 4, german, "תיקון: הודעות כפולות בהגדרות הקבוצה", { commentCount: 99_999 })
	],
	pulls: [
		pull(
			0,
			0,
			monorepo,
			"Migrate Benachrichtigungseinstellungen-Synchronisierung from the legacy notifications service to the platform event bus",
			{ state: "open", commentCount: 47 }
		)
	]
};

const onePerMonth: ProfileActivityMonth = {
	monthsAgo: 1,
	commits: 1,
	commitRepoCount: 1,
	commitRepos: [{ repo: tiny, commits: 1, recent: [{ sha: sha(7), subject: "init" }] }],
	repos: [{ ...tiny, forked: false }],
	issues: [issue(1, 0, tiny, "Jo")],
	pulls: [pull(1, 0, tiny, "Jo", { state: "closed" })]
};

export const worstActivity: ProfileActivityData = {
	months: [
		{
			...emptyMonth(5),
			commits: 3,
			commitRepoCount: 1,
			commitRepos: [{ repo: tiny, commits: 3, recent: [] }]
		},
		emptyMonth(3),
		{ ...emptyMonth(2), pulls: [pull(2, 0, german, "Ü")] },
		onePerMonth,
		worstCurrent
	],
	truncated: false
};

export const oneActivity: ProfileActivityData = {
	months: [onePerMonth, { ...onePerMonth, monthsAgo: 0 }],
	truncated: false
};

const hugeRepos: ActivityRepoRef[] = Array.from({ length: 60 }, (_, n) => ({
	repoDid: `did:plc:huge-${n}`,
	ownerDid: n % 3 === 0 ? worstCaseIdentity.did : german.ownerDid,
	ownerHandle: n % 3 === 0 ? worstCaseIdentity.handle : german.ownerHandle,
	name: `platform-integration-${String(n).padStart(2, "0")}`
}));

const hugeMonth = (monthsAgo: number): ProfileActivityMonth => {
	const commitRepos: ActivityCommitRepo[] = hugeRepos.slice(0, 10).map((repo, n) => ({
		repo,
		commits: 400 - n * 6,
		recent: Array.from({ length: 8 }, (_, k) => ({
			sha: sha(monthsAgo * 1000 + n * 10 + k),
			subject: `Regenerate API clients for integration ${n} (batch ${k + 1} of 8)`
		}))
	}));
	const repos: ActivityRepo[] = hugeRepos.map((repo, n) => ({
		...repo,
		forked: n % 2 === 0,
		description: "Generated integration package for the Northwind platform event bus"
	}));
	return {
		monthsAgo,
		commits: commitRepos.reduce((sum, entry) => sum + entry.commits, 0),
		commitRepoCount: hugeRepos.length,
		commitRepos,
		repos,
		issues: Array.from({ length: 400 }, (_, n) =>
			issue(
				monthsAgo,
				n,
				hugeRepos[n % hugeRepos.length],
				`Dependency drift detected in lockfile #${n + 1}`,
				{ state: n % 4 === 0 ? "closed" : "open", commentCount: n % 7 }
			)
		),
		pulls: Array.from({ length: 250 }, (_, n) =>
			pull(
				monthsAgo,
				n,
				hugeRepos[(n * 7) % hugeRepos.length],
				`Bump platform SDK to 12.${n}.0`,
				{ state: n % 5 === 0 ? "open" : "completed", commentCount: n % 3 }
			)
		)
	};
};

export const hugeActivity: ProfileActivityData = {
	months: Array.from({ length: 6 }, (_, n) => hugeMonth(5 - n)),
	truncated: true
};
