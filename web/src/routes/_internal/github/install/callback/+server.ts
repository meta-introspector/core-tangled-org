import type { RequestHandler } from "./$types";
import {
	authorizeUrl,
	githubCookies,
	githubEnv,
	HOME_LANDING,
	landingHref,
	newVerifier,
	open,
	pkceChallenge,
	redirectTo,
	requestOrigin,
	sealState,
	type GitHubState,
	type Landing
} from "#lib/server/github/index.ts";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";

const failure = (landing: Landing, message: string) => redirectTo(landingHref(landing, message));

export const GET: RequestHandler = async ({ url, request, cookies, platform }) => {
	const env = githubEnv(platform);
	if (!env.clientId || !env.clientSecret || !env.secret)
		return failure(HOME_LANDING, "GitHub is not configured");
	const did = cookies.get(CURRENT_DID_KEY);
	const stateParam = url.searchParams.get("state");
	const previous = await open<GitHubState>(stateParam ?? "", env.secret);
	const landing = previous?.landing ?? HOME_LANDING;
	if (!did) return failure(landing, "Sign in before connecting GitHub");
	if (stateParam && (!previous || previous.exp <= Date.now() || previous.did !== did))
		return failure(landing, "GitHub installation expired; reconnect and try again");

	const verifier = previous?.verifier ?? newVerifier();
	const state = await sealState(env.secret, { landing, did, verifier });
	githubCookies(cookies, url, request.headers).state.write(state);
	return redirectTo(
		authorizeUrl(env, requestOrigin(url, request.headers), state, await pkceChallenge(verifier))
	);
};
