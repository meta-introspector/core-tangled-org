import { describe, expect, it, vi } from "vitest";
import { createBobbinClient } from "$lib/api/client";
import { getViewerVouch, listNetworkVouches } from "$lib/api/graph";

const response = (items: unknown[] = []) =>
	new Response(JSON.stringify({ items }), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

describe("network vouches", () => {
	it("deduplicates actors and chunks requests at fifty", async () => {
		const fetch = vi.fn<typeof globalThis.fetch>(async () => response());
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch });
		const actors = Array.from({ length: 55 }, (_, index) => `did:plc:actor${index}`);
		await listNetworkVouches(ctx, [...actors, actors[0]]);
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(new URL(String(fetch.mock.calls[0][0])).searchParams.getAll("actors")).toEqual(
			actors.slice(0, 50)
		);
		expect(new URL(String(fetch.mock.calls[1][0])).searchParams.getAll("actors")).toEqual(
			actors.slice(50)
		);
	});

	it("groups tagged items by requested actor", async () => {
		const alice = "did:plc:alice";
		const bob = "did:plc:bob";
		const item = (actor: string) => ({
			actor,
			uri: `at://did:plc:viewer/sh.tangled.graph.vouch/${actor}`,
			value: {
				$type: "sh.tangled.graph.vouch",
				kind: "vouch",
				createdAt: "2026-01-01T00:00:00.000Z"
			}
		});
		const ctx = createBobbinClient({
			serviceUrl: "https://bobbin.test",
			fetch: async () => response([item(bob), item(alice), item(bob)])
		});
		const result = await listNetworkVouches(ctx, [alice, bob]);
		expect(result.items[alice]).toHaveLength(1);
		expect(result.items[bob]).toHaveLength(2);
	});

	it("looks up a viewer direct vouch on the subject actor", async () => {
		const viewer = "did:plc:viewer";
		const subject = "did:plc:subject";
		const fetch = vi.fn<typeof globalThis.fetch>(async () =>
			response([
				{
					actor: subject,
					uri: `at://${viewer}/sh.tangled.graph.vouch/${subject}`,
					value: {
						$type: "sh.tangled.graph.vouch",
						kind: "denounce",
						reason: "reason",
						createdAt: "2026-01-01T00:00:00.000Z"
					}
				}
			])
		);
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch });
		await expect(getViewerVouch(ctx, viewer, subject)).resolves.toEqual({
			kind: "denounce",
			reason: "reason"
		});
		const url = new URL(String(fetch.mock.calls[0][0]));
		expect(url.searchParams.getAll("actors")).toEqual([subject]);
	});
});
