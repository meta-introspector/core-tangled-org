import { describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";

vi.mock("$app/env", () => ({ browser: true, dev: false }));

const { load } = await import("#routes/[handle]/[repo]/+layout.ts");

const URI = "at://did:plc:repo/org.tangled.repo.manifest/self";

const switchTab = async (repo: { repoDid: string; private: boolean }, syncing: boolean) => {
	const fetch = vi.fn<Fetch>(async (input) =>
		Response.json(
			String(input).includes("enrichResponse")
				? {
						output: { items: [{ uri: URI }] },
						data: {
							[URI]: {
								"org.tangled.repo.manifest:.": {
									"org.tangled.repo.defs#repoViewBasic": {
										private: true,
										syncing
									}
								}
							}
						}
					}
				: { count: 0 }
		)
	);
	const data = { repo, syncing: Promise.resolve(true) };
	const event = {
		data,
		url: new URL("http://web.test/alice.test/secret/issues"),
		fetch,
		parent: async () => ({
			publicConfig: { bobbinUrl: "https://bobbin.test" },
			auth: { did: "did:plc:alice" }
		})
	};
	await load(event as never);
	const next = (await load(event as never)) as unknown as { syncing: Promise<boolean> };
	const asked = fetch.mock.calls.some(([input]) => String(input).includes("enrichResponse"));
	return { syncing: await next.syncing, asked };
};

describe("/[handle]/[repo] tab switch", () => {
	it("asks again whether a private repo is still syncing", async () => {
		expect(await switchTab({ repoDid: "did:plc:repo", private: true }, false)).toEqual({
			syncing: false,
			asked: true
		});
	});

	it("never asks for a public repo", async () => {
		expect((await switchTab({ repoDid: "did:plc:repo", private: false }, true)).asked).toBe(
			false
		);
	});
});
