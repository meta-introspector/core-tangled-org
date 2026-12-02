import { createDpopFetch, generateDpopKey, generatePkce } from "@atcute/oauth-crypto";
import type { BrowserContextOptions, Page } from "@playwright/test";
import { randomBytes } from "node:crypto";
import { fetch as undiciFetch, parseCookie, request } from "undici";

import { config, type Account } from "./config";
import { dispatcher, ok, parseBody, retry429 } from "./net";
import { keep } from "./record";

type StorageState = Exclude<BrowserContextOptions["storageState"], string | undefined>;
type Cookie = StorageState["cookies"][number];

export const oauthSessionPrefix = "atcute-oauth:sessions:";

export const browserAuthState = (page: Page) =>
	page.evaluate(
		(prefix) => ({
			current: localStorage.getItem("tangled.currentDid"),
			sessions: Object.keys(localStorage)
				.filter((key) => key.startsWith(prefix))
				.map((key) => key.slice(prefix.length)),
			accounts: localStorage.getItem("tangled.accounts") ?? ""
		}),
		oauthSessionPrefix
	);

interface Reply {
	status: number;
	headers: Record<string, string | string[] | undefined>;
	body: any;
}

const once = <T>(load: () => Promise<T>) => {
	let kept: Promise<T> | undefined;
	return () => {
		kept ??= load().catch((cause) => {
			kept = undefined;
			throw cause;
		});
		return kept;
	};
};

const flatHeaders = (headers: Reply["headers"]) =>
	Object.fromEntries(
		Object.entries(headers).map(([name, value]) => [name, [value ?? ""].flat().join(", ")])
	);

// undici keeps the set-cookie headers and doesn't follow redirects
const send = (
	url: string,
	method: "GET" | "POST",
	headers: Record<string, string> = {},
	json?: unknown
): Promise<Reply> =>
	retry429(async () => {
		const sentHeaders =
			json === undefined ? headers : { ...headers, "content-type": "application/json" };
		const sentBody = json === undefined ? undefined : JSON.stringify(json);
		const started = Date.now();
		const response = await request(url, {
			dispatcher,
			method,
			signal: AbortSignal.timeout(10_000),
			headers: sentHeaders,
			body: sentBody
		}).catch((error) => {
			throw new Error(`${method} ${url}: ${error.code ?? error.message}`);
		});
		const text = await response.body.text();
		keep({
			by: "node",
			method,
			url,
			status: response.statusCode,
			ms: Date.now() - started,
			request: { headers: sentHeaders, body: sentBody },
			response: { headers: flatHeaders(response.headers), body: text }
		});
		return { status: response.statusCode, headers: response.headers, body: parseBody(text) };
	});

const orgSessionOnly = "account:*?action=manage";

const accountCookie = (name: string) =>
	new URL(config.webUrl).protocol === "https:" ? `__Host-${name}` : name;
export const currentDidCookie = accountCookie("tangled.currentDid");

const clientMetadata = once(async () => {
	const client = ok(
		"the web's client metadata",
		await send(`${config.webUrl}/oauth-client-metadata.json`, "GET")
	);
	const loginScopes = client.scope.split(" ").filter((scope: string) => scope !== orgSessionOnly);
	return { ...client, scope: loginScopes.join(" ") };
});

const authServer = once(async () => {
	const resource = ok(
		"the pds resource metadata",
		await send(`${config.pdsUrl}/.well-known/oauth-protected-resource`, "GET")
	);
	const issuer = resource.authorization_servers[0];
	return ok(
		"the pds authorization server metadata",
		await send(`${issuer}/.well-known/oauth-authorization-server`, "GET")
	);
});

// the pds wants the newest dpop nonce echoed back, kept per origin
const nonces = new Map<string, string>();

const dpopPost = (dpop: typeof fetch, url: string, json: unknown) =>
	retry429(async () => {
		const response = await dpop(url, {
			method: "POST",
			signal: AbortSignal.timeout(10_000),
			headers: { "content-type": "application/json" },
			body: JSON.stringify(json)
		}).catch((error) => {
			throw new Error(`POST ${url}: ${error.cause?.code ?? error.message}`);
		});
		return { status: response.status, body: parseBody(await response.text()) };
	});

class Jar {
	private cookies = new Map<string, Cookie>();

	constructor(private host: string) {}

	take(reply: Reply) {
		for (const line of [reply.headers["set-cookie"] ?? []].flat()) {
			const parsed = parseCookie(line);
			if (!parsed) continue;
			const { name, value, maxAge, expires } = parsed;
			const ends = maxAge === undefined ? expires : Date.now() + maxAge * 1000;
			this.cookies.set(name, {
				name,
				value,
				domain: this.host,
				path: parsed.path ?? "/",
				expires: ends === undefined ? -1 : new Date(ends).getTime() / 1000,
				httpOnly: Boolean(parsed.httpOnly),
				secure: Boolean(parsed.secure),
				sameSite: parsed.sameSite ?? "Lax"
			});
		}
	}

	get header() {
		return this.all.map(({ name, value }) => `${name}=${value}`).join("; ");
	}

	value(name: string) {
		return this.cookies.get(name)?.value ?? "";
	}

	get all() {
		return [...this.cookies.values()];
	}
}

export interface Client {
	client_id: string;
	redirect_uris: string[];
	scope: string;
}

const push = async (dpop: typeof fetch, challenge: string, client: Client, loginHint?: string) => {
	const server = await authServer();
	const state = randomBytes(18).toString("base64url");
	const par = ok(
		"the pds par",
		await dpopPost(dpop, server.pushed_authorization_request_endpoint, {
			redirect_uri: client.redirect_uris[0],
			code_challenge: challenge,
			code_challenge_method: "S256",
			state,
			...(loginHint ? { login_hint: loginHint } : {}),
			response_mode: "fragment",
			response_type: "code",
			scope: client.scope,
			client_id: client.client_id
		}),
		201
	);
	return { server, state, requestUri: par.request_uri as string };
};

const authorize = async (account: Account, dpop: typeof fetch, challenge: string) => {
	const client = await clientMetadata();
	const { server, state, requestUri } = await push(dpop, challenge, client, account.handle);
	const pds = new URL(server.issuer);

	// opening the page is what sets the device and csrf cookies the calls need
	const jar = new Jar(pds.host);
	const page = `${server.authorization_endpoint}?${new URLSearchParams({
		client_id: client.client_id,
		request_uri: requestUri
	})}`;
	const opened = await send(page, "GET", {
		"sec-fetch-site": "same-site",
		"sec-fetch-mode": "navigate",
		"sec-fetch-dest": "document",
		referer: `${config.webUrl}/`
	});
	if (opened.status !== 200) throw new Error(`the pds authorize page answered ${opened.status}`);
	jar.take(opened);

	// the api only answers requests that look like they came from its own page
	const asThePage = (headers: Record<string, string> = {}) => ({
		"sec-fetch-site": "same-origin",
		"sec-fetch-mode": "same-origin",
		"sec-fetch-dest": "empty",
		origin: pds.origin,
		referer: page,
		"x-csrf-token": jar.value("csrf-token"),
		cookie: jar.header,
		...headers
	});
	const api = `${pds.origin}/@atproto/oauth-provider/~api`;
	const signingIn = await send(`${api}/sign-in`, "POST", asThePage(), {
		username: account.handle,
		password: config.password,
		remember: false,
		locale: "en"
	});
	const signedIn = ok("the pds sign in", signingIn);
	jar.take(signingIn);
	if (signedIn.account.did !== account.did)
		throw new Error(`${account.handle} signed in as ${signedIn.account.did}`);

	const consent = await send(
		`${api}/consent`,
		"POST",
		asThePage({ authorization: `Bearer ${signedIn.ephemeralToken}` }),
		{ did: account.did, scope: client.scope }
	);
	jar.take(consent);
	// consent returns a url that only bounces the code on to the web's callback
	const sent = new URL(ok("the pds consent", consent).url).searchParams;
	const code = sent.get("code");
	if (!code || sent.get("state") !== state || sent.get("iss") !== server.issuer)
		throw new Error(`the pds did not send this request's code back: ${sent}`);
	return { client, server, code, cookies: jar.all };
};

const dpopFetch = (key: Awaited<ReturnType<typeof generateDpopKey>>) =>
	createDpopFetch({
		key,
		nonces: {
			get: (origin) => nonces.get(origin),
			set: (origin, nonce) => void nonces.set(origin, nonce)
		},
		isAuthServer: true,
		// undici's fetch can't read the Request atcute builds and node's fetch can't take an undici 8
		// dispatcher, so unpack the request into a plain url and init for undici
		fetch: async (input, init) => {
			const req = new Request(input, init);
			const body = req.body ? await req.arrayBuffer() : undefined;
			const response = await undiciFetch(req.url, {
				method: req.method,
				headers: [...req.headers],
				body,
				signal: req.signal,
				dispatcher
			});
			return response as unknown as Response;
		}
	});

export const pushedRequest = async (client?: Client) => {
	const { challenge } = await generatePkce();
	const dpop = dpopFetch(await generateDpopKey(["ES256"]));
	return (await push(dpop, challenge, client ?? (await clientMetadata()))).requestUri;
};

export const mintSession = async (account: Account): Promise<StorageState> => {
	const key = await generateDpopKey(["ES256"]);
	const dpop = dpopFetch(key);
	const { verifier, challenge } = await generatePkce();
	const { client, server, code, cookies } = await authorize(account, dpop, challenge);
	const token = ok(
		"the pds token",
		await dpopPost(dpop, server.token_endpoint, {
			grant_type: "authorization_code",
			redirect_uri: client.redirect_uris[0],
			code,
			code_verifier: verifier,
			client_id: client.client_id
		})
	);
	if (token.sub !== account.did || token.token_type !== "DPoP")
		throw new Error(`the pds gave a ${token.token_type} token for ${token.sub}`);
	const granted = new Set(token.scope.split(" "));
	const missing = client.scope.split(" ").filter((scope: string) => !granted.has(scope));
	if (missing.length) throw new Error(`the pds did not grant ${missing.join(" ")}`);

	const now = Date.now();
	const pds = new URL(server.issuer).origin;
	const web = new URL(config.webUrl);
	const expiresAt = now + token.expires_in * 1000;
	const session = {
		value: {
			dpopKey: key,
			info: {
				sub: account.did,
				// the web reads aud from the did document, which names this pds
				aud: new URL(config.pdsUrl).href,
				server: {
					issuer: server.issuer,
					authorization_endpoint: server.authorization_endpoint,
					pushed_authorization_request_endpoint:
						server.pushed_authorization_request_endpoint,
					revocation_endpoint: server.revocation_endpoint,
					token_endpoint: server.token_endpoint
				}
			},
			token: {
				scope: token.scope,
				refresh: token.refresh_token,
				access: token.access_token,
				type: "DPoP",
				expires_at: expiresAt
			}
		},
		expiresAt: token.refresh_token ? null : expiresAt,
		revision: now
	};
	const nonce = nonces.get(pds);
	const webCookie = (name: string, value: string): Cookie => ({
		name,
		value,
		domain: web.host,
		path: "/",
		expires: now / 1000 + 365 * 24 * 60 * 60,
		httpOnly: false,
		secure: true,
		sameSite: "Lax"
	});
	const storage: Record<string, string> = {
		"tangled.currentHandle": account.handle,
		"atcute-oauth:version": "2",
		[oauthSessionPrefix + account.did]: JSON.stringify(session),
		"tangled.accounts": JSON.stringify([
			{ did: account.did, handle: account.handle, addedAt: Math.floor(now / 1000) }
		]),
		"tangled.currentDid": account.did
	};
	if (nonce) {
		storage[`atcute-oauth:dpopNonces:${pds}`] = JSON.stringify({
			value: nonce,
			expiresAt: now + 86_400_000,
			updatedAt: now,
			revision: now
		});
	}
	return {
		cookies: [
			...cookies,
			webCookie(currentDidCookie, encodeURIComponent(account.did)),
			webCookie(accountCookie("tangled.currentHandle"), account.handle)
		],
		origins: [
			{
				origin: web.origin,
				localStorage: Object.entries(storage).map(([name, value]) => ({ name, value }))
			}
		]
	};
};

// revokes the grant at the pds and expires the stored access token, as if the tab had sat
// past its expiry after the session was revoked somewhere else
export const revokeStoredSession = async (page: Page, account: Account) => {
	const key = oauthSessionPrefix + account.did;
	const stored = JSON.parse((await page.evaluate((key) => localStorage.getItem(key), key))!);
	const { dpopKey, info, token } = stored.value;
	const client = await clientMetadata();
	ok(
		"the pds revocation",
		await dpopPost(dpopFetch(dpopKey), info.server.revocation_endpoint, {
			token: token.refresh,
			client_id: client.client_id
		})
	);
	stored.value.token.expires_at = 0;
	await page.evaluate(
		([key, value]) => localStorage.setItem(key, value),
		[key, JSON.stringify(stored)]
	);
};

export const logIn = async (page: Page, account: Account) => {
	await page.goto("/login", { waitUntil: "networkidle" });
	await signInHere(page, account);
};

export const signInHere = async (page: Page, account: Account) => {
	// the form ignores clicks until it hydrates, so the page has to settle first
	await page.waitForLoadState("networkidle");
	// the typeahead popover covers the button, so enter submits instead
	await page.getByLabel("Handle", { exact: true }).fill(account.handle);
	await page.getByLabel("Handle", { exact: true }).press("Enter");
	await page.locator("input[type=password]").fill(config.password);
	await page.getByRole("button", { name: "Sign in", exact: true }).click();
	await page.getByRole("button", { name: "Authorize", exact: true }).click();
	// an account with no profile lands on the welcome wizard, so only leaving /oauth is waited for
	await page.waitForURL(
		(url) => url.origin === config.webUrl && !url.pathname.startsWith("/oauth")
	);
	// currentDid appears before the tokens are stored, so wait for both
	await page.waitForFunction(
		({ did, sessionKey }) =>
			localStorage.getItem("tangled.currentDid") === did &&
			localStorage.getItem(sessionKey) !== null,
		{ did: account.did, sessionKey: oauthSessionPrefix + account.did }
	);
	await page.waitForLoadState("networkidle");
};
