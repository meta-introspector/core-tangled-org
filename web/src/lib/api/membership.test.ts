import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import {
	hideMembership,
	isMembershipShown,
	revokeMembership,
	showMembership
} from "#lib/api/membership.ts";
import { deleteRecord, putRecord, readRecord } from "#lib/api/write.ts";

vi.mock("#lib/api/actAs.ts", () => ({ getOrCreateDelegatedSession: vi.fn() }));
vi.mock("#lib/api/write.ts", () => ({
	deleteRecord: vi.fn(),
	putRecord: vi.fn(),
	readRecord: vi.fn()
}));

const memberDid = "did:plc:member" as Did;
const orgDid = "did:plc:org" as Did;
const member = { sub: memberDid } as OAuthUserAgent;
const orgAgent = { sub: orgDid } as OAuthUserAgent;

beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(getOrCreateDelegatedSession).mockResolvedValue(orgAgent);
});

describe("showMembership", () => {
	it("writes the organization's grant keyed by the member and the member's acceptance keyed by the organization", async () => {
		await showMembership(member, orgDid);

		expect(getOrCreateDelegatedSession).toHaveBeenCalledWith(member, orgDid);
		expect(vi.mocked(putRecord).mock.calls).toEqual([
			[
				orgAgent,
				"org.tangled.graph.member",
				memberDid,
				{ $type: "org.tangled.graph.member", createdAt: expect.any(String) }
			],
			[
				member,
				"org.tangled.graph.membership",
				orgDid,
				{ $type: "org.tangled.graph.membership", createdAt: expect.any(String) }
			]
		]);
	});

	it("reuses an organization session it is handed", async () => {
		await showMembership(member, orgDid, orgAgent);

		expect(getOrCreateDelegatedSession).not.toHaveBeenCalled();
		expect(vi.mocked(putRecord).mock.calls[0][0]).toBe(orgAgent);
	});
});

describe("hideMembership", () => {
	it("deletes only the member's acceptance", async () => {
		await hideMembership(member, orgDid);

		expect(deleteRecord).toHaveBeenCalledWith(member, "org.tangled.graph.membership", orgDid);
		expect(deleteRecord).toHaveBeenCalledTimes(1);
	});
});

describe("revokeMembership", () => {
	it("deletes the organization's grant", async () => {
		await revokeMembership(orgAgent, memberDid);

		expect(deleteRecord).toHaveBeenCalledWith(orgAgent, "org.tangled.graph.member", memberDid);
	});
});

describe("isMembershipShown", () => {
	it("is true while the member's acceptance exists", async () => {
		vi.mocked(readRecord).mockResolvedValueOnce({ value: {}, written: null });
		vi.mocked(readRecord).mockResolvedValueOnce(null);

		expect(await isMembershipShown(member, orgDid)).toBe(true);
		expect(await isMembershipShown(member, orgDid)).toBe(false);
		expect(readRecord).toHaveBeenCalledWith(member, "org.tangled.graph.membership", orgDid);
	});
});
