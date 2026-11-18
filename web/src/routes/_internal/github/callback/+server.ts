import type { RequestHandler } from "./$types";
import {
	CALLBACK_PATH,
	githubCookies,
	githubEnv,
	HOME_LANDING,
	hasInstallations,
	installUrl,
	landingHref,
	open,
	redirectTo,
	requestOrigin,
	seal,
	TOKEN_TTL_SECONDS,
	tokenFromCode,
	type GitHubState,
	type Landing
} from "#lib/server/github/index.ts";
import { currentAccount } from "#lib/server/account.ts";
import type { GitHubError } from "#lib/github.ts";

const failure = (landing: Landing, error: GitHubError) => redirectTo(landingHref(landing, error));

export const GET: RequestHandler = async ({ url, request, cookies, platform, fetch }) => {
	const env = githubEnv(platform);
	if (!env.clientId || !env.clientSecret || !env.secret)
		return failure(HOME_LANDING, "unavailable");
	const jar = githubCookies(cookies, url, request.headers);
	const stateCookie = jar.state.read();
	const saved = await open<GitHubState>(stateCookie, env.secret);
	jar.state.clear();
	const did = currentAccount({ cookies, url, request })?.did;
	const landing = saved?.landing ?? HOME_LANDING;
	if (
		!saved ||
		!did ||
		!saved.landing ||
		saved.exp <= Date.now() ||
		!saved.verifier ||
		url.searchParams.get("state") !== stateCookie ||
		saved.did !== did
	)
		return failure(landing, "sign_in_expired");
	const code = url.searchParams.get("code");
	if (!code) return failure(landing, "denied");
	try {
		const origin = requestOrigin(url, request.headers);
		const token = await tokenFromCode(
			env,
			code,
			saved.verifier,
			`${origin}${CALLBACK_PATH}`,
			fetch
		);
		jar.token.write(
			await seal(
				{ token, did: saved.did, exp: Date.now() + TOKEN_TTL_SECONDS * 1000 },
				env.secret
			)
		);
		if (env.appSlug && !(await hasInstallations(env, token, fetch))) {
			jar.state.write(stateCookie!);
			return redirectTo(installUrl(env, stateCookie!));
		}
	} catch {
		return failure(landing, "failed");
	}
	return redirectTo(landingHref(landing));
};
