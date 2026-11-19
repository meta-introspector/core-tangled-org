import { ClientResponseError, ok } from "@atcute/client";
import type { BobbinContext } from "#lib/api/client.ts";
import { mainSchema as deleteRecordSchema } from "#lib/api/lexicons/types/com/bad-example/pocket/deleteRecord.ts";
import { mainSchema as getRecordSchema } from "#lib/api/lexicons/types/com/bad-example/pocket/getRecord.ts";
import { mainSchema as putRecordSchema } from "#lib/api/lexicons/types/com/bad-example/pocket/putRecord.ts";
import type { Nsid, Rkey } from "#lib/api/syntax.ts";

// pocket returns NotFound on missing preferences, not only RecordNotFound
const isMissing = (cause: unknown): boolean =>
	cause instanceof ClientResponseError &&
	(cause.error === "RecordNotFound" || cause.error === "NotFound");

// any failure but a missing record throws, so nobody mistakes it for a free name
export const readPocketRecord = async <T>(
	ctx: BobbinContext,
	collection: Nsid,
	rkey: Rkey
): Promise<T | null> => {
	try {
		const { value } = await ok(
			ctx.xrpc.call(getRecordSchema, { params: { collection, rkey } })
		);
		return value as T;
	} catch (cause) {
		if (isMissing(cause)) return null;
		throw cause;
	}
};

export const putPocketRecord = async (
	ctx: BobbinContext,
	collection: Nsid,
	rkey: Rkey,
	record: { $type: string }
): Promise<void> => {
	await ok(ctx.xrpc.call(putRecordSchema, { input: { collection, rkey, record } }));
};

export const deletePocketRecord = async (
	ctx: BobbinContext,
	collection: Nsid,
	rkey: Rkey
): Promise<void> => {
	try {
		await ok(ctx.xrpc.call(deleteRecordSchema, { input: { collection, rkey } }));
	} catch (cause) {
		if (!isMissing(cause)) throw cause;
	}
};
