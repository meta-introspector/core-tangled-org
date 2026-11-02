import type { CommitSummary } from "#lib/api/repo.ts";
import type { ComposeData } from "#lib/api/pullCompose.ts";
import type { GitRepoInfo } from "#lib/components/repo/types.ts";

const subjects = [
	"mark notifications read on visit",
	"move mention parsing",
	"fan out mention notifications",
	"remove unread toggle",
	"fix notification links",
	"load notifications from deliberi"
];

const oid = (index: number) => index.toString(16).repeat(40).slice(0, 40);

export const sampleCommits: CommitSummary[] = subjects.map((subject, index) => ({
	hash: oid(index),
	shortHash: oid(index).slice(0, 8),
	subject,
	body: "",
	authorName: index % 2 === 0 ? "bob" : "charlie",
	authorEmail: index % 2 === 0 ? "bob@tangled.org" : "charlie@tangled.org",
	when: "2026-08-18T12:00:00Z",
	parent: oid(index + 1),
	changeId: `I${oid(index).slice(0, 12)}`,
	commentCount: 0
}));

const branch = {
	name: "feature/notifs-ui",
	hash: oid(0),
	isDefault: false,
	when: "2026-08-10T12:00:00Z"
};

export const sampleComposeRepo: GitRepoInfo = {
	uri: "at://did:plc:owner/sh.tangled.repo/3abc",
	rkey: "3abc",
	name: "core",
	ownerDid: "did:plc:owner",
	ownerHandle: "tangled.org",
	repoDid: "did:plc:owner",
	knot: "knot.example.test",
	git: { defaultBranch: "main", isEmpty: false }
};

export const sampleCompose: ComposeData = {
	commits: sampleCommits,
	commitsError: "",
	mergeBase: "",
	sourceHead: oid(0),
	sourceRepoPath: "alice.tngl.sh/core",
	branches: [{ name: "main", hash: oid(9), isDefault: true }],
	sourceBranches: [branch],
	forkBranches: [branch],
	forks: [
		{
			uri: "at://did:plc:alice/sh.tangled.repo/3m2k1",
			repoDid: "did:plc:alice-core",
			owner: "alice.tngl.sh",
			name: "core",
			knot: "knot.example.test"
		}
	],
	source: "fork",
	sourceBranch: branch.name,
	targetBranch: "main",
	fork: "did:plc:alice-core",
	patch: "",
	sourceRepoDid: "did:plc:alice-core",
	sourceKnot: "knot.example.test",
	showDetails: true,
	prefillError: ""
};
