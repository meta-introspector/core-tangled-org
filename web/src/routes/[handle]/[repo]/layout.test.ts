import { describe, expect, it, vi } from "vitest";
import { load } from "#routes/[handle]/[repo]/+layout.server.ts";
import type { Fetch } from "#lib/fetch.ts";

const OWNER_DID = "did:plc:epbi6paber3mxm7237xkwvj5";

const json = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const loadEvent = (handle: string, visibility?: "private", syncing = false) => ({
	url: new URL(`http://web.test/${OWNER_DID}/proposal`),
	params: { handle: OWNER_DID, repo: "proposal" },
	isDataRequest: false,
	request: new Request("http://web.test"),
	fetch: vi.fn<Fetch>().mockImplementation(async (input) => {
		const url = String(input);
		if (url.includes("resolveMiniDoc")) return json({ did: OWNER_DID, handle });
		if (url.includes("getRepoByName")) {
			return json({
				uri: `at://did:plc:repo/org.tangled.repo.manifest/self`,
				value: {
					$type: "org.tangled.repo.manifest",
					declaration: { owner: OWNER_DID, name: "proposal" },
					visibility,
					createdAt: "2026-10-01T00:00:00Z"
				}
			});
		}
		if (url.includes("enrichResponse")) {
			const uri = "at://did:plc:repo/org.tangled.repo.manifest/self";
			return json({
				output: { items: [{ uri }] },
				data: {
					[uri]: {
						"org.tangled.repo.manifest:.": {
							"org.tangled.repo.defs#repoViewBasic": { private: true, syncing }
						}
					}
				}
			});
		}
		return json({}, 404);
	}),
	parent: async () => ({
		publicConfig: { bobbinUrl: "https://bobbin.test" },
		auth: { did: OWNER_DID }
	}),
	route: { id: "/[handle]/[repo]" }
});

const loadRepo = async (handle: string) => {
	const event = {
		url: new URL(`http://web.test/${OWNER_DID}/proposal`),
		params: { handle: OWNER_DID, repo: "proposal" },
		isDataRequest: false,
		request: new Request("http://web.test"),
		fetch: vi.fn<Fetch>().mockImplementation(async (input) => {
			const url = String(input);
			if (url.includes("resolveMiniDoc")) return json({ did: OWNER_DID, handle });
			if (url.includes("getRepoByName")) {
				return json({
					uri: `at://did:plc:repo/org.tangled.repo.manifest/self`,
					value: {
						$type: "org.tangled.repo.manifest",
						declaration: { owner: OWNER_DID, name: "proposal" },
						createdAt: "2026-10-01T00:00:00Z"
					}
				});
			}
			return json({}, 404);
		}),
		parent: async () => ({
			publicConfig: { bobbinUrl: "https://bobbin.test" },
			auth: null
		}),
		route: { id: "/[handle]/[repo]" }
	} as never;
	const data = (await load(event)) as unknown as { repo: { ownerHandle: string } };
	return data.repo;
};

describe("/[handle]/[repo] owner", () => {
	it("addresses the repo by did when the handle is invalid", async () => {
		expect((await loadRepo("handle.invalid")).ownerHandle).toBe(OWNER_DID);
	});

	it("still redirects a did to a valid handle", async () => {
		await expect(loadRepo("opensocial.group")).rejects.toMatchObject({
			status: 307,
			location: "/opensocial.group/proposal"
		});
	});
});

describe("/[handle]/[repo] syncing", () => {
	it("tells a member their private repo is still syncing", async () => {
		const data = (await load(loadEvent(OWNER_DID, "private", true) as never)) as unknown as {
			syncing: Promise<boolean>;
		};
		await expect(data.syncing).resolves.toBe(true);
	});

	it("never asks for a public repo", async () => {
		const event = loadEvent(OWNER_DID, undefined, true);
		const data = (await load(event as never)) as unknown as { syncing: Promise<boolean> };
		await expect(data.syncing).resolves.toBe(false);
		const asked = event.fetch.mock.calls.map(([input]) => String(input));
		expect(asked.filter((url) => url.includes("enrichResponse"))).toEqual([]);
	});
});
