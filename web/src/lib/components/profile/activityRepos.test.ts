import { describe, expect, it } from "vitest";
import { groupByRepo } from "#lib/components/profile/activityRepos.ts";
import type { ActivityRepoRef } from "#lib/components/profile/types.ts";

describe("groupByRepo", () => {
	it("groups items per repo, busiest repo first, keeping item order", () => {
		const core: ActivityRepoRef = {
			repoDid: "did:plc:core",
			ownerDid: "did:plc:tangled",
			ownerHandle: "tangled.org",
			name: "core"
		};
		const hop: ActivityRepoRef = {
			repoDid: "did:plc:hop",
			ownerDid: "did:plc:eti",
			ownerHandle: "eti.tf",
			name: "hop"
		};
		const items = [
			{ id: 1, repo: hop },
			{ id: 2, repo: core },
			{ id: 3, repo: core }
		];

		expect(groupByRepo(items)).toEqual([
			{ repo: core, items: [items[1], items[2]] },
			{ repo: hop, items: [items[0]] }
		]);
	});
});
