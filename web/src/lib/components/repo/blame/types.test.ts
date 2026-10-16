import { describe, expect, it } from "vitest";
import { commitForLine, type Blame } from "#lib/components/repo/blame/types.ts";

const commit = (sha: string) => ({
	sha,
	subject: sha,
	when: "2026-06-01T12:30:00Z",
	author: { name: "alice", email: "alice@tangled.org" }
});

const blame: Blame = [
	{ start: 1, count: 2, commit: commit("aaa") },
	{ start: 3, count: 4, commit: commit("bbb") },
	{ start: 7, count: 1, commit: commit("ccc") }
];

describe("commitForLine", () => {
	it("finds both ends of every one-based run", () => {
		expect(commitForLine(blame, 1)?.sha).toBe("aaa");
		expect(commitForLine(blame, 2)?.sha).toBe("aaa");
		expect(commitForLine(blame, 3)?.sha).toBe("bbb");
		expect(commitForLine(blame, 6)?.sha).toBe("bbb");
		expect(commitForLine(blame, 7)?.sha).toBe("ccc");
	});

	it("returns undefined outside the blamed lines", () => {
		expect(commitForLine(blame, 0)).toBeUndefined();
		expect(commitForLine(blame, 8)).toBeUndefined();
	});
});
