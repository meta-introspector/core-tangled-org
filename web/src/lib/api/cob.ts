import {
	parseCanonicalResourceUri,
	type CanonicalResourceUri,
	type Cid,
	type Did,
	type Nsid
} from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { mintServiceAuth } from "$lib/auth/agent";
import { clear } from "$lib/api/cache";
import { buildUrl, toResponseError } from "$lib/api/_request";
import { recordUriOf } from "$lib/api/syntax";

export interface CobRef {
	uri: CanonicalResourceUri;
	cid: Cid;
}

export interface CobRecord<T> extends CobRef {
	value: T;
}

const CREATE_NSID = "com.atproto.repo.createRecord";
const PUT_NSID = "com.atproto.repo.putRecord";
const DELETE_NSID = "com.atproto.repo.deleteRecord";
const GET_NSID = "com.atproto.repo.getRecord";
const EDITOR_FIELD = "x-tngl-editor";

export const cobRefOf = (view: { uri: string; cid?: string | null }): CobRef => {
	if (!view.cid) throw new Error(`${view.uri} is missing its cid, so it can't be changed`);
	return { uri: recordUriOf(view.uri), cid: view.cid };
};

export const knotProcedure = async <T>(
	agent: OAuthUserAgent,
	knot: URL,
	repo: Did,
	nsid: string,
	input: Record<string, unknown>
): Promise<T> => {
	// the knot checks aud against the repo did, not its own did:web
	const token = await mintServiceAuth(agent, { aud: repo, lxm: nsid });
	const response = await fetch(buildUrl(knot.origin, nsid), {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			authorization: `Bearer ${token}`
		},
		body: JSON.stringify({ repo, ...input })
	});
	if (!response.ok) throw await toResponseError(response);
	clear();
	return (await response.json()) as T;
};

const refFrom = ({ uri, cid }: { uri: string; cid: Cid }): CobRef => ({
	uri: recordUriOf(uri),
	cid
});

// the knot mints the rkey and refuses ours, except on label defs
export const createCob = async <T extends { $type: string }>(
	agent: OAuthUserAgent,
	knot: URL,
	repo: Did,
	collection: Nsid,
	record: T,
	rkey?: string
): Promise<CobRef> =>
	refFrom(await knotProcedure(agent, knot, repo, CREATE_NSID, { collection, rkey, record }));

// the knot refuses this unless from is still the current version
export const editCob = async <T extends { $type: string }>(
	agent: OAuthUserAgent,
	knot: URL,
	from: CobRef,
	record: T
): Promise<CobRef> => {
	const { repo, collection, rkey } = parseCanonicalResourceUri(from.uri);
	const input = { collection, rkey, swapRecord: from.cid, record };
	return refFrom(await knotProcedure(agent, knot, repo, PUT_NSID, input));
};

export const eraseCob = async (agent: OAuthUserAgent, knot: URL, from: CobRef): Promise<void> => {
	const { repo, collection, rkey } = parseCanonicalResourceUri(from.uri);
	await knotProcedure(agent, knot, repo, DELETE_NSID, { collection, rkey, swapRecord: from.cid });
};

// read from the knot because bobbin can lag behind and an edit naming an old cid gets refused
export const readCob = async <T>(knot: URL, uri: CanonicalResourceUri): Promise<CobRecord<T>> => {
	const { repo, collection, rkey } = parseCanonicalResourceUri(uri);
	const response = await fetch(buildUrl(knot.origin, GET_NSID, { repo, collection, rkey }), {
		headers: { accept: "application/json" }
	});
	if (!response.ok) throw await toResponseError(response);
	const read = (await response.json()) as CobRecord<T>;
	return { ...read, uri: recordUriOf(read.uri) };
};

// the knot sets the editor itself and refuses a record that already has one
export const updateCob = async <T extends { $type: string }>(
	agent: OAuthUserAgent,
	knot: URL,
	uri: CanonicalResourceUri,
	mutate: (current: T) => T
): Promise<CobRecord<T>> => {
	const current = await readCob<T>(knot, uri);
	const { [EDITOR_FIELD]: _, ...stored } = current.value as T & { [EDITOR_FIELD]?: string };
	const value = mutate(stored as T);
	return { ...(await editCob(agent, knot, current, value)), value };
};
