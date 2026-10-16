import { describe, expect, it, vi } from "vitest";
import { createBobbinClient } from "#lib/api/client.ts";
import {
	commitAtRef,
	diffFileKind,
	diffFileName,
	diffFileStat,
	listCommits,
	toMirrorCommitDetail,
	toMirrorCommitSummary,
	type MirrorCommit,
	type MirrorFileDiff
} from "#lib/api/gitmirror.ts";

const signature = (when: string) => ({ name: "alice", email: "alice@example.com", when });

const commit = (oid: string, extra: Partial<MirrorCommit> = {}): MirrorCommit => ({
	oid,
	parents: [],
	tree: "tree",
	author: signature("2025-09-22T10:40:35+09:00"),
	committer: signature("2025-09-22T10:44:00+09:00"),
	message: "subject",
	extraHeaders: [],
	...extra
});

describe("gitmirror.listCommits", () => {
	it("queries the listCommits nsid with the repo dids", async () => {
		const fetchMock = vi.fn<typeof globalThis.fetch>().mockResolvedValue(
			new Response(JSON.stringify({ commits: [commit("abc")] }), {
				status: 200,
				headers: { "content-type": "application/json" }
			})
		);
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch: fetchMock });

		const page = await listCommits(ctx, {
			repos: ["did:plc:fork", "did:plc:repo"] as never,
			ranges: ["base..head"],
			limit: 2
		});

		const url = new URL(String(fetchMock.mock.calls[0][0]));
		expect(url.pathname).toBe("/xrpc/org.tangled.temp.git.listCommits");
		// array params repeat rather than joining
		expect(url.searchParams.getAll("repos")).toEqual(["did:plc:fork", "did:plc:repo"]);
		expect(url.searchParams.getAll("ranges")).toEqual(["base..head"]);
		expect(url.searchParams.get("limit")).toBe("2");
		expect(page.commits).toHaveLength(1);
	});
});

describe("gitmirror.commitAtRef", () => {
	it("recovers the exact hash when commit-time ordering returns an ancestor first", async () => {
		const wanted = "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8";
		const fetchMock = vi
			.fn<typeof globalThis.fetch>()
			.mockResolvedValueOnce(
				new Response(JSON.stringify({ commits: [commit("1".repeat(40))] }), {
					headers: { "content-type": "application/json" }
				})
			)
			.mockResolvedValueOnce(
				new Response(JSON.stringify({ commits: [commit(wanted)] }), {
					headers: { "content-type": "application/json" }
				})
			);
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch: fetchMock });

		await expect(commitAtRef(ctx, "did:plc:repo" as never, wanted)).resolves.toMatchObject({
			oid: wanted
		});

		const retry = new URL(String(fetchMock.mock.calls[1][0]));
		expect(retry.pathname).toBe("/xrpc/org.tangled.temp.git.listCommitsByRef");
		expect(retry.searchParams.getAll("ranges")).toEqual([`${wanted}^..${wanted}`]);
		expect(retry.searchParams.get("limit")).toBe("100");
	});
});

describe("gitmirror.toMirrorCommitSummary", () => {
	it("splits the message and picks up the change id", () => {
		const summary = toMirrorCommitSummary(
			commit("9a925efef6a0e6dfcd2d4317b4a1eee8752928b8", {
				message: "pulls: log the range\n\nthe lexicon has no range param",
				extraHeaders: [
					{ key: "gpgsig", value: "..." },
					{ key: "change-id", value: "kmzwvxqouwxnvzsnvtwyprxlpuoymqrt" }
				]
			})
		);

		expect(summary).toEqual({
			hash: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
			shortHash: "9a925efe",
			subject: "pulls: log the range",
			body: "the lexicon has no range param",
			authorName: "alice",
			authorEmail: "alice@example.com",
			// the committer date wins, like the other commit converters
			when: "2025-09-22T10:44:00+09:00",
			changeId: "kmzwvxqouwxnvzsnvtwyprxlpuoymqrt"
		});
	});
});

describe("gitmirror.toMirrorCommitDetail", () => {
	it("maps signatures and commit trailers for the commit header", () => {
		const detail = toMirrorCommitDetail(
			commit("9a925efef6a0e6dfcd2d4317b4a1eee8752928b8", {
				author: {
					name: "alice",
					email: "did:plc:alice",
					when: "2025-09-22T10:40:35+09:00"
				},
				message: "subject\n\nbody\n\nCo-authored-by: Bob <bob@example.com>"
			})
		);

		expect(detail).toMatchObject({
			hash: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
			subject: "subject",
			body: "body\n\nCo-authored-by: Bob <bob@example.com>",
			authorDid: "did:plc:alice",
			authorWhen: "2025-09-22T10:40:35+09:00",
			committerName: "alice",
			committerWhen: "2025-09-22T10:44:00+09:00",
			coAuthors: [{ name: "Bob", email: "bob@example.com" }]
		});
	});
});

const src = (path: string, extra: Partial<MirrorFileDiff["lhsSrc"]> = {}) => ({
	path,
	oid: "oid",
	size: 10,
	isBinary: false,
	isSubmodule: false,
	...extra
});

const fileDiff = (
	lhs: string,
	rhs: string,
	hunks: MirrorFileDiff["hunks"] = [],
	extra: Partial<MirrorFileDiff> = {}
): MirrorFileDiff => ({
	lhsSrc: src(lhs),
	rhsSrc: src(rhs),
	hunks,
	hasSyntacticChanges: false,
	...extra
});

describe("gitmirror diff mappers", () => {
	it("names a file by its surviving side", () => {
		expect(diffFileName(fileDiff("a.ts", "a.ts"))).toBe("a.ts");
		expect(diffFileName(fileDiff("gone.ts", ""))).toBe("gone.ts");
		expect(diffFileName(fileDiff("", "added.ts"))).toBe("added.ts");
	});

	it("reads the change kind off the two sides", () => {
		expect(diffFileKind(fileDiff("a.ts", "a.ts"))).toBe("changed");
		expect(diffFileKind(fileDiff("", "a.ts"))).toBe("new");
		expect(diffFileKind(fileDiff("a.ts", ""))).toBe("deleted");
		expect(diffFileKind(fileDiff("a.ts", "b.ts"))).toBe("renamed");

		// what gitmirror actually sends: both sides named, the absent one a null oid
		const absent = src("a.ts", { oid: "0".repeat(40), size: 0 });
		expect(diffFileKind({ ...fileDiff("a.ts", "a.ts"), lhsSrc: absent })).toBe("new");
		expect(diffFileKind({ ...fileDiff("a.ts", "a.ts"), rhsSrc: absent })).toBe("deleted");
	});

	it("counts line pairs: one side is pure, both sides is a replacement", () => {
		const hunks = [
			{
				novelLhs: [3],
				novelRhs: [3, 4],
				// line 3 replaced, line 4 added
				lines: [{ lhs: 3, rhs: 3 }, { rhs: 4 }]
			},
			{
				novelLhs: [9],
				novelRhs: [],
				// line 9 deleted
				lines: [{ lhs: 9 }]
			}
		];
		expect(diffFileStat(fileDiff("a.ts", "a.ts", hunks))).toEqual({
			insertions: 2,
			deletions: 2
		});
		expect(diffFileStat(fileDiff("a.ts", "a.ts"))).toEqual({ insertions: 0, deletions: 0 });
	});
});
