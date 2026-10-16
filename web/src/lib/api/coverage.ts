import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { jsonGet } from "#lib/api/_request.ts";

export interface Coverage {
	ready: boolean;
	eventsProcessed: number;
	lastCursor: number;
}

export const getCoverage = (ctx: BobbinContext, init?: XrpcRequestInit): Promise<Coverage> =>
	jsonGet<Coverage>(ctx, "org.tangled.bobbin.getCoverage", undefined, init);
