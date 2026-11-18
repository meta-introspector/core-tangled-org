import { describe, expect, it, vi } from "vitest";
import type * as OrgTangledRepoDefs from "#lib/api/lexicons/types/org/tangled/repo/defs.ts";
import { toRepoCard } from "#lib/components/timeline/mappers.ts";

vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));

const view = (extra: Partial<OrgTangledRepoDefs.RepoViewBasic> = {}) =>
	({
		did: "did:plc:repo",
		slug: "core",
		createdAt: "2026-08-01T00:00:00Z",
		owner: { did: "did:plc:alice", handle: "alice.test" },
		...extra
	}) as OrgTangledRepoDefs.RepoViewBasic;

describe("toRepoCard", () => {
	it("marks a card private when bobbin says the repo is", () => {
		expect(toRepoCard(view({ private: true })).private).toBe(true);
	});

	it("leaves a public repo's card public", () => {
		expect(toRepoCard(view()).private).toBe(false);
	});
});
