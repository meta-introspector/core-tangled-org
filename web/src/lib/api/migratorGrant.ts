import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import {
	approveConsent,
	bindAuthorizationRequest,
	callbackParams,
	loadConsent,
	type ConsentData
} from "#lib/api/actAs.ts";
import type { Fetch } from "#lib/fetch.ts";

export class MigratorGrantWithheld extends Error {
	constructor() {
		super("Only owners of this organization can authorize the migrator for it.");
		this.name = "MigratorGrantWithheld";
	}
}

const GRANT_ROUTE = "/_internal/github/migrator/grant";

export const consentWithheld = (consent: ConsentData): boolean =>
	consent.scopes.some(
		(scope) =>
			scope.restricted === true ||
			(scope.effective_scope != null && scope.effective_scope !== scope.scope)
	) || (consent.permission_sets ?? []).some((set) => set.restricted === true);

const startGrant = async (orgDid: Did, fetcher: Fetch): Promise<URL> => {
	const response = await fetcher(`${GRANT_ROUTE}/start?did=${encodeURIComponent(orgDid)}`, {
		method: "POST"
	});
	const data: unknown = await response.json().catch(() => null);
	const url = data && typeof data === "object" && "url" in data ? data.url : null;
	if (!response.ok || typeof url !== "string" || !URL.canParse(url))
		throw new Error("The migrator could not start authorizing.");
	return new URL(url);
};

const finishGrant = async (params: URLSearchParams, fetcher: Fetch): Promise<void> => {
	const response = await fetcher(`${GRANT_ROUTE}/callback?${params}`, { method: "POST" });
	if (!response.ok) throw new Error("The migrator could not finish authorizing.");
};

export const authorizeMigratorAs = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	fetcher: Fetch = fetch
): Promise<void> => {
	const authorizationUrl = await startGrant(orgDid, fetcher);
	const requestUri = authorizationUrl.searchParams.get("request_uri");
	if (!requestUri) throw new Error("The migrator's authorization request has no request_uri.");
	await bindAuthorizationRequest(controllerAgent, orgDid, requestUri, authorizationUrl);
	const consent = await loadConsent(authorizationUrl, requestUri);
	if (consentWithheld(consent)) throw new MigratorGrantWithheld();
	const redirect = await approveConsent(authorizationUrl, requestUri, consent);
	await finishGrant(callbackParams(redirect, authorizationUrl.origin), fetcher);
};
