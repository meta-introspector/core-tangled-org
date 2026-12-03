import { expect, it, vi } from "vitest";
import { createBotLookup } from "#lib/api/botAccounts.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { BULK_LIMIT } from "#lib/api/records.ts";

it("batches distinct profiles and marks only records with the bot self-label", async () => {
	const fetch = vi.fn(async (request: Request) => {
		const uris = new URL(request.url).searchParams.getAll("actors");
		return Response.json({
			items: uris.slice(0, 2).map((uri) => ({
				uri,
				value: {
					$type: "org.tangled.actor.profile",
					labels: { values: [{ val: uri.includes("actor0/") ? "bot" : "!warn" }] }
				}
			}))
		});
	});
	const lookup = createBotLookup(
		createBobbinClient({
			serviceUrl: "https://example.test",
			fetch: (input, init) => fetch(new Request(input, init))
		})
	);
	const actors = Array.from({ length: BULK_LIMIT + 1 }, (_, i) => `did:web:actor${i}` as const);
	const flags = await Promise.all([actors[0], ...actors].map(lookup));
	expect(flags.slice(0, 2)).toEqual([true, true]);
	expect(flags.slice(2)).not.toContain(true);
	expect(
		fetch.mock.calls.map(([req]) => new URL(req.url).searchParams.getAll("actors").length)
	).toEqual([BULK_LIMIT, 1]);
});
