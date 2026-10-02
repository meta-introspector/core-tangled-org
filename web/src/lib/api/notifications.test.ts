import { describe, expect, it, vi } from "vitest";
import { hydrateNotifications, type NotificationItem } from "$lib/api/notifications";
import { createBobbinClient, type BobbinContext } from "$lib/api/client";

const collaborationOffer: NotificationItem = {
	uri: "at://did:plc:scallop/sh.tangled.repo.collaboratorInvite/did:plc:limpet",
	type: "collaborator_invited",
	category: "work",
	actorDid: "did:plc:akshay",
	read: false,
	createdAt: "2026-06-01T00:00:00.000Z",
	repoDid: "did:plc:scallop"
};

// the knot is the pds hosting the repo did
const repoRecord = (knot: string) => ({
	$type: "org.tangled.repo.manifest",
	declaration: { owner: "did:plc:akshay", slug: "shoal" },
	createdAt: "2026-05-01T00:00:00.000Z",
	pds: `https://${knot}`
});

const ctxWithRepo = ({ pds, ...value }: ReturnType<typeof repoRecord>) =>
	createBobbinClient({
		serviceUrl: "https://bobbin.oyster.cafe",
		fetch: vi.fn<typeof globalThis.fetch>(async (input) => {
			const url = String(input);
			if (url.includes("sh.tangled.repo.getReposByRepoDids"))
				return Response.json({
					items: [
						{
							uri: "at://did:plc:scallop/org.tangled.repo.manifest/self",
							cid: "bafy",
							value
						}
					]
				});
			if (url.includes("identifier=did%3Aplc%3Ascallop"))
				return Response.json({ did: "did:plc:scallop", handle: "handle.invalid", pds });
			return new Response(null, { status: 404 });
		})
	});

const ctxWithoutBobbin = () => ({ xrpc: { call: vi.fn() } }) as unknown as BobbinContext;

describe("an offer the row can act on", () => {
	it.each(["did:plc:scallop/path", "scallop", "..", ""])(
		"offers nothing to accept where %s can't be an acceptance record key",
		async (repoDid) => {
			const rows = await hydrateNotifications(ctxWithRepo(repoRecord("knot.nel.pet")), [
				{ ...collaborationOffer, repoDid }
			]);

			expect(rows[0].offer).toBeUndefined();
		}
	);

	it("a collaboration offer takes its knot from the repo record, never from the row", async () => {
		const rows = await hydrateNotifications(ctxWithRepo(repoRecord("knot.nel.pet")), [
			collaborationOffer
		]);

		expect(rows[0].offer).toEqual({
			kind: "collaboration",
			knot: new URL("https://knot.nel.pet"),
			subject: "did:plc:scallop"
		});
	});

	it("offers nothing where the repo record's host won't parse into a url", async () => {
		const rows = await hydrateNotifications(
			ctxWithRepo(repoRecord("knot.nel.pet:not-a-port")),
			[collaborationOffer]
		);

		expect(rows[0].offer).toBeUndefined();
	});

	it("offers nothing when bobbin can't serve the repo record", async () => {
		const rows = await hydrateNotifications(ctxWithoutBobbin(), [collaborationOffer]);

		expect(rows[0].offer).toBeUndefined();
	});

	it("leaves every other notification type alone", async () => {
		const rows = await hydrateNotifications(ctxWithRepo(repoRecord("knot.nel.pet")), [
			{ ...collaborationOffer, type: "followed" }
		]);

		expect(rows[0].offer).toBeUndefined();
	});
});
