import { describe, expect, it } from "vitest";
import { PINNED_LIMIT, pinnedWith } from "#lib/api/pinning.ts";
import type { ProfileRecord } from "#lib/api/records.ts";

const profile = {
	$type: "org.tangled.actor.profile",
	description: "Hi.",
	isOrganization: true,
	pinnedRepositories: ["did:plc:a"]
} as ProfileRecord;

describe("pinnedWith", () => {
	it("appends a pinned repository and keeps the rest of the profile", () => {
		expect(pinnedWith(profile, "did:plc:b", true)).toEqual({
			...profile,
			pinnedRepositories: ["did:plc:a", "did:plc:b"]
		});
	});

	it("does not pin the same repository twice", () => {
		expect(pinnedWith(profile, "did:plc:a", true).pinnedRepositories).toEqual(["did:plc:a"]);
	});

	it("drops the field when the last repository is unpinned", () => {
		expect(pinnedWith(profile, "did:plc:a", false)).not.toHaveProperty("pinnedRepositories");
	});

	it("starts a profile record when there is none", () => {
		expect(pinnedWith(null, "did:plc:a", true)).toEqual({
			$type: "org.tangled.actor.profile",
			pinnedRepositories: ["did:plc:a"]
		});
	});

	it("refuses to pin past the limit", () => {
		const full = {
			...profile,
			pinnedRepositories: Array.from({ length: PINNED_LIMIT }, (_, i) => `did:plc:${i}`)
		} as ProfileRecord;
		expect(() => pinnedWith(full, "did:plc:new", true)).toThrow("Unpin a repository first.");
	});
});
