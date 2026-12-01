import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { knotProcedure } from "#lib/api/cob.ts";
import { knotCapabilities } from "#lib/api/knot.ts";
import type * as MintLink from "#lib/api/lexicons/types/org/tangled/repo/mintLink.ts";
import { capabilityOf, nsidOf, type Did, type KnotOrigin, type Nsid } from "#lib/api/syntax.ts";

export const KNOT_LINK_CAPABILITY = capabilityOf("knot-link");

export const GIT_READ_LINK_METHOD = nsidOf("org.tangled.git.uploadPack");

const MINT_LINK_NSID = nsidOf("org.tangled.repo.mintLink");

type Scalar = string | number | boolean;
export type LinkParams = Record<string, Scalar | readonly Scalar[]>;

export class KnotLacksLinks extends Error {
	constructor(readonly knot: KnotOrigin) {
		super(`${knot} can't hand out private downloads yet. Ask its admin to update the knot.`);
		this.name = "KnotLacksLinks";
	}
}

const onKnot = (knot: KnotOrigin, url: string): URL | undefined => {
	try {
		const target = new URL(url);
		return target.protocol === "https:" && target.host === new URL(`https://${knot}`).host
			? target
			: undefined;
	} catch {
		return undefined;
	}
};

export const mintLink = async (
	agent: OAuthUserAgent,
	knot: KnotOrigin,
	repoDid: Did,
	method: Nsid,
	params: LinkParams,
	download?: string
): Promise<MintLink.$output> => {
	const capabilities = await knotCapabilities(knot);
	if (capabilities && !capabilities.includes(KNOT_LINK_CAPABILITY))
		throw new KnotLacksLinks(knot);
	const link = await knotProcedure<MintLink.$output>(
		agent,
		knot,
		repoDid,
		MINT_LINK_NSID,
		{ method, params, download },
		{ signal: AbortSignal.timeout(10_000), invalidate: false }
	);
	const target = onKnot(knot, link.url);
	if (!target) throw new Error(`${knot} sent a link that doesn't point at itself.`);
	if (method === GIT_READ_LINK_METHOD && (!target.username || !target.password))
		throw new Error(`${knot} didn't send an authenticated git url.`);
	return link;
};
