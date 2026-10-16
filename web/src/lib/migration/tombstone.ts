import type * as OrgTangledShTombstone from "#lib/api/lexicons/types/org/tangled/shTombstone.ts";
import { datetimeOf, nsidOf, recordKeyOf } from "#lib/api/syntax.ts";

// hydrant has to watch this collection
export const TOMBSTONE_COLLECTION = nsidOf("org.tangled.shTombstone");
export const TOMBSTONE_RKEY = recordKeyOf("self");

export const tombstoneRecord = (now: Date = new Date()): OrgTangledShTombstone.Main => ({
	$type: "org.tangled.shTombstone",
	createdAt: datetimeOf(now.toISOString())
});
