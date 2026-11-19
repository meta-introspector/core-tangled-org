import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
import type { Main as DeclarationRecord } from "#lib/api/lexicons/types/org/tangled/repo/declaration.ts";
import { readPocketRecord } from "#lib/api/pocket.ts";
import { fetchRepoByName } from "#lib/api/repo.ts";
import { nsidOf, type Rkey } from "#lib/api/syntax.ts";

export const DECLARATION_COLLECTION = nsidOf("org.tangled.repo.declaration");

// don't block public repos when pocket is down
export const nameTaken = async (
	agent: OAuthUserAgent,
	pocket: BobbinContext,
	rkey: Rkey,
	hidden: boolean
): Promise<boolean> => {
	// client without an agent keeps the proposed name off the owner's pds
	const bobbin = createBobbinClient({ serviceUrl: pocket.serviceUrl });
	if (await fetchRepoByName(bobbin, agent.sub, rkey)) return true;
	const held = await readPocketRecord<DeclarationRecord>(
		pocket,
		DECLARATION_COLLECTION,
		rkey
	).catch((cause: unknown) => {
		if (hidden) throw cause;
		return null;
	});
	return held !== null;
};
