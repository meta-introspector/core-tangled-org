import type { Did as RawDid } from "@atcute/lexicons/syntax";
import { buildUrl } from "#lib/api/_request.ts";
import { cached } from "#lib/api/cache.ts";
import { proxyPathOf, type Did } from "#lib/api/syntax.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";
import { identityResolver } from "#lib/auth.svelte.ts";

const orgPdsUrl = (orgDid: RawDid): Promise<URL> =>
	cached(
		`org-pds:${orgDid}`,
		60_000,
		async () => new URL((await identityResolver.resolve(orgDid)).pds)
	);

export const orgPdsSupportsDelegation = async (orgDid: RawDid): Promise<boolean> =>
	cached(`org-pds-delegation:${orgDid}`, 60_000, async () => {
		const pds = (await orgPdsUrl(orgDid)).href;
		const response = await fetch(buildUrl(pds, proxyPathOf("_delegation.getScopePresets")));
		if (response.status === 404) return false;
		if (!response.ok) throw new Error(`The PDS at ${pds} returned ${response.status}.`);
		return true;
	});

// did:web of the Tranquil PDS that's hosting this org. Will be null when the org's pds isn't an instance of a Tranquil PDS
export const orgServiceDid = async (orgDid: RawDid): Promise<Did | null> =>
	(await orgPdsSupportsDelegation(orgDid))
		? serviceDidForHost((await orgPdsUrl(orgDid)).host)
		: null;
