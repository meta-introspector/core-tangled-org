import { expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { accessFor } from "#lib/api/access.ts";
import { createAppviewClient } from "#lib/api/appview.ts";
import { loadSitePanel } from "#lib/api/sites.ts";
import type { Fetch } from "#lib/fetch.ts";
import { load } from "./+page";

it("does not load a private repo's sites panel, even for its admin", async () => {
	const handle = vi.fn<Fetch>(async () => Response.json({}));
	const fetch = vi.fn<Fetch>(async () => Response.json({}));
	const agent = {
		handle,
		session: {
			token: {
				scope: "rpc:org.tangled.temp.repo.getSiteConfig?aud=did:web:sites.test%23tangled_sites"
			}
		}
	} as unknown as OAuthUserAgent;
	const repo = { private: true, repoDid: "did:plc:hiddenrepo", git: { defaultBranch: "main" } };
	const event = {
		fetch,
		parent: async () => ({
			repo,
			publicConfig: { bobbinUrl: "https://bobbin.test" },
			access: accessFor("owner")
		})
	} as unknown as Parameters<typeof load>[0];
	const ctx = createAppviewClient({ apiUrl: "https://sites.test", agent, fetch });
	const result = await Promise.resolve(load(event)).then(
		() => loadSitePanel(ctx, repo.repoDid).catch((cause: unknown) => cause),
		(cause: unknown) => cause
	);
	expect(handle.mock.calls.map(([input]) => String(input))).toEqual([]);
	expect(fetch).not.toHaveBeenCalled();
	expect(result).toMatchObject({ status: 404, body: { message: "Not found" } });
});
