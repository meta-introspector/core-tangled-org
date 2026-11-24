import type { RequestEvent } from "@sveltejs/kit";
import { json } from "@sveltejs/kit";
import { getConfig } from "#lib/server/config.ts";
import { noStore } from "#lib/server/github/http.ts";
import { claimedServiceAuthDid, sessionActor } from "#lib/server/github/session.ts";

export const privateSourceToken = async (
	event: Pick<RequestEvent, "request" | "platform" | "cookies" | "url">,
	authorization: string
) => {
	const session = await sessionActor(event, event.platform);
	return session && claimedServiceAuthDid(authorization) === session.did ? session.token : null;
};

export const forwardMigratorTask = async (
	{ request, platform, fetch }: Pick<RequestEvent, "request" | "platform" | "fetch">,
	method: "createTask" | "retryJob",
	authorization: string,
	body: Record<string, unknown>
): Promise<Response> => {
	try {
		const upstream = await fetch(
			`${getConfig(platform).migratorUrl}/xrpc/org.tangled.temp.migrator.${method}`,
			{
				method: "POST",
				redirect: "error",
				headers: {
					authorization,
					"content-type": "application/json",
					accept: "application/json"
				},
				body: JSON.stringify(body),
				signal: request.signal
			}
		);
		const headers = new Headers(upstream.headers);
		headers.set("cache-control", "no-store");
		return new Response(upstream.body, {
			status: upstream.status,
			statusText: upstream.statusText,
			headers
		});
	} catch {
		return json(
			{ error: "UpstreamFailure", message: "the migrator is unavailable" },
			{ status: 502, headers: noStore() }
		);
	}
};
