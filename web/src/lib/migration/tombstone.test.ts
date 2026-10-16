import { is } from "@atcute/lexicons/validations";
import { describe, expect, it } from "vitest";
import { mainSchema } from "#lib/api/lexicons/types/org/tangled/shTombstone.ts";
import { TOMBSTONE_COLLECTION, tombstoneRecord } from "#lib/migration/tombstone.ts";

describe("tombstoneRecord", () => {
	it("is a valid org.tangled.shTombstone record", () => {
		const record = tombstoneRecord(new Date("2026-01-01T00:00:00.000Z"));

		expect(is(mainSchema, record)).toBe(true);
		expect(record.$type).toBe(TOMBSTONE_COLLECTION);
	});
});
