import { getRequestEvent } from "$app/server";
import type { Fetch } from "#lib/fetch.ts";
import { resolveEmailToDid as lookup } from "#lib/server/emailDid.ts";

export const resolveEmailToDid = async (_fetch: Fetch, emails: readonly string[]) => {
	const { fetch, platform } = getRequestEvent();
	return lookup(fetch, emails, platform);
};
