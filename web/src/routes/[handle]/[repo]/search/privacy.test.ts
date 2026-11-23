import { expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
import { searchCode } from "#lib/api/search.ts";
import type { Fetch } from "#lib/fetch.ts";
import { load } from "./+page";

it("does not send a private repo's code query through the PDS", async () => {
	const handle = vi.fn<Fetch>(async () => Response.json({ results: [] }));
	const agent = {
		handle,
		session: {
			token: {
				scope: "rpc:org.tangled.temp.search.searchCode?aud=did:web:bobbin.test%23tangled_bobbin"
			}
		}
	} as unknown as OAuthUserAgent;
	const repo = {
		private: true,
		repoDid: "did:plc:hiddenrepo" as const,
		git: { defaultBranch: "main" }
	};
	const event = {
		url: new URL("https://tangled.test/alice.test/private/search?q=hidden-symbol"),
		parent: async () => ({ repo })
	} as unknown as Parameters<typeof load>[0];
	const result = await Promise.resolve(load(event)).then(
		(data) =>
			searchCode(
				createAuthenticatedBobbinClient({ bobbinUrl: "https://bobbin.test" }, agent),
				{
					q: data!.query,
					repo: repo.repoDid
				}
			),
		(cause: unknown) => cause
	);
	expect(handle.mock.calls.map(([input]) => String(input))).toEqual([]);
	expect(result).toMatchObject({ status: 404, body: { message: "Not found" } });
});
