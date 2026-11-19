import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { describe, expect, it, vi } from "vitest";
import { didOf, type KnotOrigin } from "#lib/api/syntax.ts";

const minted = vi.hoisted(() => vi.fn());
vi.mock("#lib/api/knotLink.ts", () => ({ mintLink: minted }));

const { openPrivateArtifact } = await import("#lib/api/artifact.ts");

const knot = "knot.test" as KnotOrigin;
const repoDid = didOf("did:plc:repoproof");
const target = { knot, repoDid };
const agent = {} as OAuthUserAgent;
const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";
const artifact = { blobCid: BLOB_CID, name: "release 1.0 é.tar.gz" };
const LINK = `https://knot.test/xrpc/com.atproto.sync.getBlob?cid=${BLOB_CID}&did=did%3Aplc%3Arepoproof&token=link`;

const downloadNameSent = async (name: string) => {
	minted.mockClear();
	minted.mockResolvedValue({ url: LINK, expiresAt: "2026-11-19T22:41:00.000Z" });
	await openPrivateArtifact(agent, target, { ...artifact, name }, vi.fn());
	return minted.mock.calls[0][5];
};

describe("opening a private repo's artifact", () => {
	it("asks the knot for a link to this blob that saves under the artifact's name", async () => {
		await downloadNameSent(artifact.name);

		expect(minted).toHaveBeenCalledWith(
			agent,
			knot,
			repoDid,
			"com.atproto.sync.getBlob",
			{ did: repoDid, cid: BLOB_CID },
			artifact.name
		);
	});

	it("hands the browser the link the knot minted, so it streams the file itself", async () => {
		minted.mockResolvedValue({ url: LINK, expiresAt: "2026-11-19T22:41:00.000Z" });
		const navigate = vi.fn();

		await openPrivateArtifact(agent, target, artifact, navigate);

		expect(navigate).toHaveBeenCalledOnce();
		expect(navigate).toHaveBeenCalledWith(LINK);
	});

	it.each([
		["an empty name", "", BLOB_CID],
		["a name of 255 bytes", "é".repeat(127) + "a", "é".repeat(127) + "a"],
		["a name of 256 bytes", "é".repeat(128), BLOB_CID]
	])("names the download for %s, falling back to the cid", async (_, name, sent) => {
		expect(await downloadNameSent(name)).toBe(sent);
	});

	it("doesn't navigate when the mint fails", async () => {
		minted.mockRejectedValue(new Error("not a member"));
		const navigate = vi.fn();

		await expect(openPrivateArtifact(agent, target, artifact, navigate)).rejects.toThrow(
			"not a member"
		);
		expect(navigate).not.toHaveBeenCalled();
	});
});
