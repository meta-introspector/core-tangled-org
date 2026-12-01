import { describe, expect, it, vi } from "vitest";
import { isHttpError } from "@sveltejs/kit";
import { readFileSync } from "node:fs";
import { errorPage } from "#lib/server/page.ts";
import { resolveRepoViewFromParams } from "#lib/server/repo.ts";
import type { Fetch } from "#lib/fetch.ts";

const errorTemplate = readFileSync(new URL("../../error.html", import.meta.url), "utf8");

const OWNER_DID = "did:plc:kelp";

const json = (body: unknown): Response =>
	new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });

const event = (handle: string) => {
	const fetchMock = vi.fn<Fetch>().mockImplementation(async (input) => {
		const target = String(input);
		if (target.includes("resolveActor")) {
			return json({
				actor: { did: OWNER_DID, handle: "handle.invalid" },
				repo: {
					uri: "at://did:plc:reef/org.tangled.repo.manifest/self",
					value: {
						$type: "org.tangled.repo.manifest",
						declaration: { owner: OWNER_DID, name: "reef" },
						createdAt: "2026-10-01T00:00:00Z"
					}
				}
			});
		}
		return json({});
	});
	return {
		url: new URL(`http://web.test/${handle}/reef`),
		params: { handle, repo: "reef" },
		fetch: fetchMock
	};
};

describe("resolveRepoViewFromParams", () => {
	it("accepts DID as handle param", async () => {
		const { doc, view } = await resolveRepoViewFromParams(event(OWNER_DID) as never);

		expect(doc.did).toBe(OWNER_DID);
		expect(view.uri).toBe("at://did:plc:reef/org.tangled.repo.manifest/self");
	});

	it("shows a manual retry if access is changing on the static settings page", async () => {
		const request = event("alice.test");
		request.fetch.mockResolvedValue(
			Response.json(
				{ error: "SpaceUpdating", message: "this repository is updating, try again" },
				{ status: 503 }
			)
		);
		const cause = await resolveRepoViewFromParams(request).catch((error: unknown) => error);
		if (!isHttpError(cause, 503)) throw new Error("Expected a 503", { cause });
		const response = errorPage(
			errorTemplate,
			new Request(request.url),
			cause.status,
			cause.body
		);
		const html = await response.text();
		expect(response.status).toBe(503);
		expect(html).toContain("<h1>This repository is updating</h1>");
		expect(html).toContain('<a href="">Try again</a>');
		expect(request.fetch).toHaveBeenCalledOnce();
	});

	it("404 on BS instead of tryna resolve as actors", async () => {
		const bare = event("bareword");

		await expect(resolveRepoViewFromParams(bare as never)).rejects.toMatchObject({
			status: 404
		});
		expect(bare.fetch).not.toHaveBeenCalled();
	});
});
