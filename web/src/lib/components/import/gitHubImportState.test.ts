import { describe, expect, it } from "vitest";
import {
	createRememberedGrant,
	createRunGuard,
	isMigratable,
	matchJobToRepo,
	resolveKnotOptions
} from "#lib/components/import/gitHubImportState.svelte.ts";

describe("matchJobToRepo", () => {
	const repos = [
		{ id: 1, name: "original-name" },
		{ id: 2, name: "another-repo" }
	];

	it("matches renamed repository by draft name when target name differs from github name", () => {
		const drafts = {
			1: { name: "renamed-tangled-repo", rkey: "renamed-tangled-repo" },
			2: { name: "another-repo", rkey: "another-repo" }
		};

		const matched = matchJobToRepo({ name: "renamed-tangled-repo" }, repos, drafts);
		expect(matched).toEqual({ id: 1, name: "original-name" });
	});

	it("matches renamed repository case-insensitively by draft rkey", () => {
		const drafts = {
			1: { name: "CamelCaseRepo", rkey: "camelcaserepo" }
		};

		const matched = matchJobToRepo({ name: "camelcaserepo" }, repos, drafts);
		expect(matched).toEqual({ id: 1, name: "original-name" });
	});

	it("matches repository by job ID when migration has succeeded", () => {
		const drafts = {
			1: {
				name: "custom-name",
				migration: { status: "success", jobId: "job-123" }
			}
		};

		const matched = matchJobToRepo({ id: "job-123", name: "unexpected-name" }, repos, drafts);
		expect(matched).toEqual({ id: 1, name: "original-name" });
	});

	it("falls back to original github repository name when draft name does not match", () => {
		const drafts = {
			2: { name: "another-repo" }
		};

		const matched = matchJobToRepo({ name: "another-repo" }, repos, drafts);
		expect(matched).toEqual({ id: 2, name: "another-repo" });
	});

	it("returns undefined when no repository or draft matches", () => {
		const matched = matchJobToRepo({ name: "unknown-repo" }, repos, {});
		expect(matched).toBeUndefined();
	});
});

describe("resolveKnotOptions", () => {
	it("resolves array synchronously", async () => {
		const result = await resolveKnotOptions(["knot1.test", "knot2.test"]);
		expect(result).toEqual(["knot1.test", "knot2.test"]);
	});

	it("resolves promise asynchronously before returning", async () => {
		const promise = Promise.resolve(["async-knot.test"]);
		const result = await resolveKnotOptions(promise);
		expect(result).toEqual(["async-knot.test"]);
	});
});

describe("isMigratable", () => {
	it.each([
		["no attempt yet", undefined, true],
		["idle", { status: "idle" }, true],
		["failed attempt", { status: "error" }, true],
		["queued", { status: "queued" }, false],
		["cloning", { status: "cloning" }, false],
		["pushing", { status: "pushing" }, false],
		["submitting", { status: "submitting" }, false],
		["landed", { status: "success", jobStatus: "completed" }, false],
		["landed but failed", { status: "success", jobStatus: "failed" }, true],
		[
			"landed but needs authorization",
			{ status: "success", jobStatus: "authorization_required" },
			true
		]
	])("treats a row with %s as migratable: %s", (_name, migration, expected) => {
		expect(isMigratable(migration as never)).toBe(expected);
	});
});

describe("createRunGuard", () => {
	it("lets the newest run own the busy flag", () => {
		const guard = createRunGuard();
		const first = guard.begin();
		expect(guard.owns(first)).toBe(true);
		const second = guard.begin();
		expect(guard.owns(first)).toBe(false);
		expect(guard.owns(second)).toBe(true);
	});

	it("keeps ownership when nothing newer started", () => {
		const guard = createRunGuard();
		const only = guard.begin();
		expect(guard.owns(only)).toBe(true);
		expect(guard.owns(only)).toBe(true);
	});
});

describe("createRememberedGrant", () => {
	const fakeStorage = () => {
		const map = new Map<string, string>();
		return {
			map,
			getItem: (k: string) => map.get(k) ?? null,
			setItem: (k: string, v: string) => void map.set(k, v),
			removeItem: (k: string) => void map.delete(k)
		};
	};

	it("remembers a confirmed grant across loads", () => {
		const storage = fakeStorage();
		const latch = createRememberedGrant(storage, "k");
		expect(latch.restore()).toBe(false);
		latch.confirm();
		expect(storage.map.get("k")).toBe("true");
		expect(createRememberedGrant(storage, "k").restore()).toBe(true);
	});

	it("forgets the grant when the owner disconnects", () => {
		const storage = fakeStorage();
		const latch = createRememberedGrant(storage, "k");
		latch.confirm();
		latch.clear();
		expect(latch.restore()).toBe(false);
	});

	it("survives a storage that refuses to write", () => {
		const hostile = {
			getItem: () => null,
			setItem: () => {
				throw new Error("private mode");
			},
			removeItem: () => {
				throw new Error("private mode");
			}
		};
		const latch = createRememberedGrant(hostile, "k");
		expect(() => latch.confirm()).not.toThrow();
		expect(() => latch.clear()).not.toThrow();
		expect(createRememberedGrant(null, "k").restore()).toBe(false);
	});
});
