import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createServiceContext, type AppviewContext } from "#lib/api/appview.ts";
import type { Fetch } from "#lib/fetch.ts";

export { authedGet, authedPost } from "#lib/api/appview.ts";
export type DeliberiContext = AppviewContext;

export interface CreateDeliberiOptions {
	deliberiUrl: string;
	agent: OAuthUserAgent;
	fetch?: Fetch;
}

export const createDeliberiClient = ({
	deliberiUrl,
	agent,
	fetch
}: CreateDeliberiOptions): DeliberiContext =>
	createServiceContext("deliberi", deliberiUrl, agent, fetch);
