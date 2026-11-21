import {
	readReceipt,
	saveReceipt,
	withRefreshLock,
	REFRESH_MESSAGE,
	type RefreshMessage,
	type SignedRefresh,
	type TokenResponse
} from "#lib/auth/refreshJournal.ts";

const isNonEmpty = (value: unknown): value is string =>
	typeof value === "string" && value.length > 0;

// wait for the lock before authorizing or a late worker could spend the token
const authorize = (port: MessagePort) =>
	new Promise<SignedRefresh>((resolve, reject) => {
		const cleanup = () => {
			clearTimeout(timer);
			port.onmessage = null;
			port.onmessageerror = null;
		};
		const timer = setTimeout(() => {
			cleanup();
			reject(new Error("refresh not authorized"));
		}, 2000);
		port.onmessageerror = () => {
			cleanup();
			reject(new Error("refresh authorization failed"));
		};
		port.onmessage = ({ data }) => {
			cleanup();
			resolve(data);
		};
		port.postMessage({ ready: true });
	});

const rotate = async ({ sub, ticket, fingerprint }: RefreshMessage, port: MessagePort) =>
	withRefreshLock(sub, async () => {
		const prior = await readReceipt(sub);
		const signed = await authorize(port);
		if (prior?.fingerprint === fingerprint && prior.response) {
			// stamp the new ticket because onSessionSaved only drops matching tickets
			await saveReceipt(sub, { ...prior, ticket });
			return { response: prior.response };
		}
		if (
			!signed ||
			!isNonEmpty(signed.url) ||
			typeof signed.body !== "string" ||
			!isNonEmpty(signed.proof)
		)
			return {};
		const { url, body, proof } = signed;
		const form = new URLSearchParams(body);
		if (form.get("grant_type") !== "refresh_token" || !form.has("refresh_token")) return {};
		// fail before spending the refresh token if indexeddb isn't writable
		await saveReceipt(sub, { ticket, fingerprint });
		const signal = AbortSignal.timeout(30_000);
		let response: Response;
		let result: TokenResponse;
		try {
			response = await fetch(url, {
				method: "POST",
				headers: { "content-type": "application/x-www-form-urlencoded", dpop: proof },
				body,
				signal
			});
			const headers: [string, string][] = [];
			for (const key of ["content-type", "dpop-nonce"]) {
				const value = response.headers.get(key);
				if (value !== null) headers.push([key, value]);
			}
			result = {
				status: response.status,
				headers,
				body: await response.text(),
				received: Date.now()
			};
		} catch {
			return { networkError: true };
		}
		if (
			response.ok &&
			response.headers.get("content-type")?.split(";")[0].trim().toLowerCase() ===
				"application/json"
		) {
			try {
				const json = JSON.parse(result.body);
				if (
					json &&
					typeof json === "object" &&
					json.sub === sub &&
					json.token_type === "DPoP" &&
					json.scope &&
					json.access_token
				) {
					await saveReceipt(sub, { ticket, fingerprint, response: result });
				}
			} catch {
				// still return the response if saving or parsing fails
			}
		}
		return { response: result };
	});

interface RefreshEvent {
	origin: string;
	data: RefreshMessage;
	ports: readonly MessagePort[];
	waitUntil(task: Promise<void>): void;
}

export const handleRefresh = (event: RefreshEvent) => {
	const {
		data,
		ports: [port]
	} = event;
	if (
		event.origin !== location.origin ||
		data?.type !== REFRESH_MESSAGE ||
		!isNonEmpty(data.sub) ||
		!isNonEmpty(data.ticket) ||
		!isNonEmpty(data.fingerprint) ||
		!port
	)
		return;
	event.waitUntil(
		rotate(data, port)
			.catch(() => ({}))
			.then((reply) => {
				try {
					port.postMessage(reply);
				} catch {
				} finally {
					port.close();
				}
			})
	);
};
