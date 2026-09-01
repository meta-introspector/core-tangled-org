import { describe, expect, it, vi } from "vitest";
import { hydrateNotifications, type NotificationItem } from "./notifications";
import type { BobbinContext } from "./client";

const knotOffer: NotificationItem = {
	uri: "at://did:web:knot.oyster.cafe/sh.tangled.knot.memberInvite/did:plc:limpet",
	type: "knot_invited",
	category: "work",
	actorDid: "did:plc:akshay",
	read: false,
	createdAt: "2026-06-01T00:00:00.000Z",
	knotDid: "did:web:knot.oyster.cafe"
};

const ctxWithoutBobbin = () => ({ xrpc: { call: vi.fn() } }) as unknown as BobbinContext;

describe("hydrateNotifications", () => {
	it.each([
		["did:web:knot.oyster.cafe", "knot.oyster.cafe"],
		["did:web:knot.oyster.cafe%3A8443", "knot.oyster.cafe:8443"],
		["did:web:knot.oyster.cafe%zz", "did:web:knot.oyster.cafe%zz"]
	])("builds knot summary from row's own %s", async (knotDid, domain) => {
		const rows = await hydrateNotifications(ctxWithoutBobbin(), [{ ...knotOffer, knotDid }]);
		expect(rows[0].knot).toEqual({ did: knotDid, domain });
	});

	it("leaves knot unset where row omits knotDid", async () => {
		const { knotDid: _knotDid, ...withoutKnot } = knotOffer;
		const rows = await hydrateNotifications(ctxWithoutBobbin(), [
			{ ...withoutKnot, type: "followed" }
		]);
		expect(rows[0].knot).toBeUndefined();
	});
});
