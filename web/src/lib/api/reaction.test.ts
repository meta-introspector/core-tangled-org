import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cidOf, atUriOf } from "#lib/api/syntax.ts";
import { putRecord } from "#lib/api/write.ts";

vi.mock("#lib/api/write.ts", () => ({ putRecord: vi.fn(), deleteRecord: vi.fn() }));

const agent = { sub: "did:plc:alice" } as unknown as OAuthUserAgent;
const subject = {
	uri: atUriOf("at://did:plc:secretrepo/org.tangled.track.ticket/3lkissue"),
	cid: cidOf("bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e")
};

afterEach(() => vi.clearAllMocks());

describe("react", () => {
	it("never falls back to the writer's pds without a home", async () => {
		const { react } = await import("#lib/api/reaction.ts");
		await expect(react(agent, undefined as never, subject, "👍")).rejects.toThrow();
		expect(putRecord).not.toHaveBeenCalled();
	});
});
