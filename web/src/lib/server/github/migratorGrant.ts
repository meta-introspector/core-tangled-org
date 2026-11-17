import { json } from "@sveltejs/kit";
import type { RequestEvent } from "@sveltejs/kit";
import { getConfig } from "#lib/server/config.ts";
import { noStore } from "#lib/server/github/http.ts";

type GrantEvent = Pick<RequestEvent, "platform" | "fetch" | "request">;

export const grantError = (status: number, error: string, message: string): Response =>
	json({ error, message }, { status, headers: noStore() });

export const migratorUnavailable = (): Response =>
	grantError(502, "UpstreamFailure", "the migrator is unavailable");

export const migratorRedirect = async (event: GrantEvent, path: string): Promise<URL | null> => {
	const base = getConfig(event.platform).migratorUrl;
	const upstream = await event.fetch(`${base}${path}`, {
		redirect: "manual",
		signal: event.request.signal
	});
	const location = upstream.headers.get("location");
	if (upstream.status < 300 || upstream.status >= 400 || !location) return null;
	return URL.parse(location, base);
};
