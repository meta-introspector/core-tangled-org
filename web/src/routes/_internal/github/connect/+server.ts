import type { RequestHandler } from "./$types";
import {
	authorizeUrl,
	githubCookies,
	githubEnv,
	hasInstallations,
	installUrl,
	landingFrom,
	landingHref,
	newVerifier,
	pkceChallenge,
	redirectTo,
	requestOrigin,
	sealState,
	sessionToken
} from "#lib/server/github/index.ts";
import { currentAccount } from "#lib/server/account.ts";
import type { GitHubError } from "#lib/github.ts";

export const GET: RequestHandler = async ({ url, request, cookies, platform, fetch }) => {
	const landing = landingFrom(url.searchParams.get("return_to"));
	const failure = (error: GitHubError) => redirectTo(landingHref(landing, error));
	const did = currentAccount({ cookies, url, request })?.did;
	if (!did) return failure("signed_out");
	const env = githubEnv(platform);
	if (!env.clientId || !env.clientSecret || !env.secret) return failure("unavailable");
	const verifier = newVerifier();
	const state = await sealState(env.secret, { landing, did, verifier });
	githubCookies(cookies, url, request.headers).state.write(state);

	const token = await sessionToken({ cookies, url, request }, platform);
	const installed = token ? await hasInstallations(env, token, fetch).catch(() => false) : false;
	return redirectTo(
		env.appSlug && token && !installed
			? installUrl(env, state)
			: authorizeUrl(
					env,
					requestOrigin(url, request.headers),
					state,
					await pkceChallenge(verifier)
				)
	);
};
