import { Client, ok } from "@atcute/client";
import { mainSchema as getServiceAuthSchema } from "@atcute/atproto/types/server/getServiceAuth";
import { isDid, type AtprotoAudience } from "@atcute/lexicons/syntax";
import { didOf, type Did, type Nsid } from "#lib/api/syntax.ts";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { missingPermissions } from "#lib/auth/scopes.ts";

export const createClient = (agent: OAuthUserAgent, proxy?: AtprotoAudience): Client =>
	new Client({ handler: agent, proxy: proxy ?? null });

export interface ServiceAuthOptions {
	aud: Did | AtprotoAudience;
	lxm: Nsid;
	// clamped to at least 60s, matching appview's service client.
	expiresInSeconds?: number;
	signal?: AbortSignal;
}

// pds refuses did:web:https%3A//host as an invalid did
const hostOf = (hostOrUrl: string): string =>
	/^[a-z][a-z0-9+.-]*:\/\//i.test(hostOrUrl)
		? new URL(hostOrUrl).host
		: hostOrUrl.replace(/\/+$/, "");

// did:web service id, with ports percent-encoded like serviceauth didweb.
export const serviceDidForHost = (hostOrUrl: string): Did =>
	didOf(`did:web:${hostOf(hostOrUrl).replace(/:/g, "%3A")}`);

export const hostForServiceDid = (did: string): string | null => {
	if (!isDid(did) || !did.startsWith("did:web:")) return null;
	const encoded = did.slice("did:web:".length);
	if (/%(?![0-9A-Fa-f]{2})/.test(encoded)) return null;
	const host = encoded.replace(/%3A/gi, ":").replace(/\.+$/, "").toLowerCase();
	return host || null;
};

export class MissingGrant extends Error {
	constructor(
		readonly lxm: Nsid,
		readonly aud: Did | AtprotoAudience
	) {
		super("This session doesn't have permission to do this yet. Sign in again to allow it.");
		this.name = "MissingGrant";
	}
}

// mint a service-auth jwt for knot/spindle xrpc calls.
export const mintServiceAuth = async (
	agent: OAuthUserAgent,
	{ aud, lxm, expiresInSeconds = 60, signal }: ServiceAuthOptions
): Promise<string> => {
	const wanted = { resource: "rpc", lxm, aud } as const;
	if (missingPermissions(agent.session.token.scope, [wanted]).length > 0)
		throw new MissingGrant(lxm, aud);
	const client = createClient(agent);
	const exp = Math.floor(Date.now() / 1000) + Math.max(expiresInSeconds, 60);
	const { token } = await ok(
		client.call(getServiceAuthSchema, {
			params: { aud, exp, lxm },
			signal
		})
	);
	return token;
};
