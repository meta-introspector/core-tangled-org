import { expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";
import { GET } from "./+server";

vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({
		bobbinUrl: "https://bobbin.test",
		camoUrl: "https://camo.test",
		camoSecret: "test-key"
	})
}));

const did = "did:plc:hiddenrepo";
const cid = "bafyreigp5x4xzzqafp3kcrv3s23igsghnuf6rpy7s5azk4wxhp4avjlz4a";
const get = (fetch: Fetch) => GET({ params: { did, cid }, fetch } as Parameters<typeof GET>[0]);

it.each([true, false])("does not sign a private repo's image (member=%s)", async (member) => {
	const fetch = vi.fn<Fetch>(async (input) => {
		const path = new URL(String(input)).pathname;
		if (path.endsWith("getReposByRepoDids")) {
			return Response.json({
				items: member
					? [
							{
								uri: `at://${did}/org.tangled.repo.manifest/self`,
								value: { visibility: "private" }
							}
						]
					: []
			});
		}
		return Response.json({ did, handle: "handle.invalid", pds: "https://knot.test" });
	});
	const response = await get(fetch);
	expect(response.headers.get("location")).toBeNull();
	expect(response.status).toBe(404);
	expect(response.headers.get("cache-control")).toBe("private, no-store");
	if (member) expect(fetch).toHaveBeenCalledOnce();
});

it.each(["actor", "public repo"])("still signs an image for a known %s", async (kind) => {
	const fetch = vi.fn<Fetch>(async (input) =>
		String(input).includes("getReposByRepoDids")
			? Response.json({ items: kind === "actor" ? [] : [{ value: {} }] })
			: Response.json({
					did,
					handle: kind === "actor" ? "alice.test" : "handle.invalid",
					pds: "https://pds.test"
				})
	);
	const response = await get(fetch);
	expect(response.status).toBe(302);
	expect(response.headers.get("location")).toMatch(/^https:\/\/camo\.test\//);
	expect(response.headers.get("cache-control")).toContain("public");
});

it("does not resolve a blob identity if repo visibility is unavailable", async () => {
	const fetch = vi.fn<Fetch>(async () =>
		Response.json({ error: "unavailable" }, { status: 503 })
	);
	const response = await get(fetch);
	expect(response.status).toBe(404);
	expect(response.headers.get("cache-control")).toBe("private, no-store");
	expect(response.headers.get("location")).toBeNull();
	expect(fetch).toHaveBeenCalledOnce();
});
