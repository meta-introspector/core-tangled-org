import type { ConfigureOAuthOptions, TokenInfo } from "@atcute/oauth-browser-client";
import { toBase64Url } from "#lib/base64url.ts";
import {
	asResponse,
	dropReceipt,
	readReceipt,
	REFRESH_MESSAGE,
	withRefreshLock,
	type RefreshMessage,
	type SignedRefresh,
	type TokenResponse
} from "#lib/auth/refreshJournal.ts";

const controller = () => {
	try {
		return navigator.serviceWorker?.controller;
	} catch {
		return null;
	}
};

const askWorker = (worker: ServiceWorker, message: RefreshMessage, signed: SignedRefresh) =>
	new Promise<TokenResponse>((resolve, reject) => {
		const { port1, port2 } = new MessageChannel();
		const close = () => {
			clearTimeout(timer);
			port1.onmessage = null;
			port1.onmessageerror = null;
			port1.close();
			port2.close();
		};
		const fail = () => {
			close();
			reject(new Error("refresh worker unavailable"));
		};
		let authorized = false;
		let timer = setTimeout(fail, 2000);
		port1.onmessageerror = fail;
		port1.onmessage = ({ data }) => {
			if (!authorized && data?.ready) {
				authorized = true;
				clearTimeout(timer);
				timer = setTimeout(fail, 35_000);
				try {
					port1.postMessage(signed);
				} catch {
					fail();
				}
				return;
			}
			if (data?.networkError) {
				close();
				reject(new RefreshNetworkError("Failed to fetch"));
				return;
			}
			if (!data?.response) return fail();
			close();
			resolve(data.response);
		};
		try {
			worker.postMessage(message, [port2]);
		} catch {
			fail();
		}
	});

class RefreshNetworkError extends TypeError {}

const consumed = new Map<string, string>();

const fetchRefresh = async (request: Request, sub: string, token: TokenInfo): Promise<Response> => {
	const worker = controller();
	let fingerprint: string;
	try {
		fingerprint = await crypto.subtle
			.digest(
				"SHA-256",
				new TextEncoder().encode(JSON.stringify([request.url, token.access, token.refresh]))
			)
			.then(toBase64Url);
	} catch {
		return fetch(request);
	}
	const proof = request.headers.get("dpop");
	if (worker && proof) {
		try {
			const ticket = crypto.randomUUID();
			const response = await askWorker(
				worker,
				{ type: REFRESH_MESSAGE, sub, ticket, fingerprint },
				{
					url: request.url,
					proof,
					body: await request.clone().text()
				}
			);
			if (response.status >= 200 && response.status < 300) consumed.set(sub, ticket);
			return asResponse(response);
		} catch (error) {
			// the post was already sent. retrying would risk invalid_grant if the server saw it
			if (error instanceof RefreshNetworkError) throw error;
		}
	}
	// wait for any in-flight worker write before deciding to send the request directly
	const recovered = await withRefreshLock(sub, () => readReceipt(sub)).catch(() => undefined);
	if (recovered?.fingerprint === fingerprint && recovered.response) {
		consumed.set(sub, recovered.ticket);
		return asResponse(recovered.response);
	}
	return fetch(request);
};

const release = (sub: string, deleted: boolean) => {
	const ticket = consumed.get(sub);
	consumed.delete(sub);
	if (!ticket && !deleted) return;
	void withRefreshLock(sub, async () => {
		if (deleted || (await readReceipt(sub))?.ticket === ticket) await dropReceipt(sub);
	}).catch(() => {});
};

export const refreshTransport = {
	fetchRefresh,
	onSessionSaved: (sub) => release(sub, false),
	onSessionDeleted: (sub) => release(sub, true)
} satisfies Partial<ConfigureOAuthOptions>;
