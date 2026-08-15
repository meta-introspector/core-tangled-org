import type { BobbinContext, QueryValue, XrpcRequestInit } from "./client";
import type { Nsid } from "@atcute/lexicons/syntax";
import { INVALID_HANDLE, type MiniDoc } from "./identity";
import { jsonPost } from "./_request";

// these are the payload types. The code also stores payloads under these same keys in the
// data sidecar.
export const TYPE_COUNT = "sh.tangled.query.enrichResponse#count";
export const TYPE_DISTINCT_AUTHORS = "sh.tangled.query.enrichResponse#distinctAuthors";
export const TYPE_VIEWER = "sh.tangled.query.enrichResponse#viewer";
export const TYPE_MINIDOC = "blue.microcosm.identity.resolveMiniDoc";

export type RecordPath = string & {};
export type EnvelopePath = ".repo" | ".collection" | ".rkey" | ".";
export type LinkSource = `${Nsid}:${RecordPath | EnvelopePath}`;

export interface LinkDescriptor {
	source: LinkSource;
	type: string;
	targets?: RecordPath[];
}

// one payload per TYPE_* key above: a tally, a viewer's record uri (null when there is
// none), or a resolved identity document
export type EnrichPayload = number | string | null | MiniDoc;

// data[ref][source][type] holds a payload. The shape of the payload changes with the type.
export type Sidecar = Record<string, Record<string, Record<string, EnrichPayload>>>;

export interface Enriched<O> {
	output: O;
	data: Sidecar;
}

export interface EnrichRequest {
	xrpc: string;
	params?: Record<string, QueryValue>;
	enrich: LinkDescriptor[];
	viewer?: string;
}

export const enrich = <O>(
	ctx: BobbinContext,
	req: EnrichRequest,
	init?: XrpcRequestInit
): Promise<Enriched<O>> =>
	jsonPost<Enriched<O>, EnrichRequest>(ctx, "sh.tangled.query.enrichResponse", req, init);

export const countOf = (data: Sidecar, ref: string | undefined, source: LinkSource): number =>
	// SAFETY: the payload key picks the branch of EnrichPayload. bobbin answers a count
	// descriptor with a tally, so this slot is a number whenever it is present.
	(ref !== undefined && (data[ref]?.[source]?.[TYPE_COUNT] as number | undefined)) || 0;

export const distinctAuthorsOf = (
	data: Sidecar,
	ref: string | undefined,
	source: LinkSource
): number =>
	// SAFETY: as countOf — a distinctAuthors descriptor answers with a tally.
	(ref !== undefined && (data[ref]?.[source]?.[TYPE_DISTINCT_AUTHORS] as number | undefined)) ||
	0;

// undefined means there is no viewer, or the descriptor does not apply. null means there is
// no record for this link.
export const viewerUriOf = (
	data: Sidecar,
	ref: string | undefined,
	source: LinkSource
): string | null | undefined =>
	// SAFETY: a viewer descriptor answers with the viewer's record uri, or null when the
	// viewer has no such record.
	ref !== undefined
		? (data[ref]?.[source]?.[TYPE_VIEWER] as string | null | undefined)
		: undefined;

export const miniDocOf = (
	data: Sidecar,
	did: string | undefined,
	source: LinkSource
): MiniDoc | undefined =>
	// SAFETY: a minidoc descriptor answers with the resolved identity document.
	did !== undefined ? (data[did]?.[source]?.[TYPE_MINIDOC] as MiniDoc | undefined) : undefined;

export const handleOf = (data: Sidecar, did: string | undefined, source: LinkSource): string =>
	miniDocOf(data, did, source)?.handle ?? INVALID_HANDLE;
