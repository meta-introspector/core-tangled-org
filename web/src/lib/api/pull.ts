import { parseCanonicalResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { mintServiceAuth, serviceDidForHost } from "$lib/auth/agent";
import { attested, knotProcedure, type CobRef, type KnotWrite } from "$lib/api/cob";
import { createTicket, eraseTicket, type TicketProse } from "$lib/api/ticket";
import {
	didOf,
	nsidOf,
	type AtUri,
	type Did,
	type GitOid,
	type KnotOrigin,
	type Nsid
} from "$lib/api/syntax";
import { buildUrl, toResponseError } from "$lib/api/_request";

export interface PatchRange {
	base: GitOid;
	head: GitOid;
}

export interface PatchSource {
	repo: Did;
	branch: string;
}

const SUBMIT_PATCH_NSID = nsidOf("org.tangled.review.submitPatch");

export const createPatch = async (
	agent: OAuthUserAgent,
	knot: KnotOrigin,
	ticket: AtUri,
	{ base, head }: PatchRange,
	source: PatchSource
): Promise<CobRef> => {
	const { repo, rkey } = parseCanonicalResourceUri(ticket);
	const patch = {
		ticket: rkey,
		base: { oid: base },
		head: { oid: head },
		sourceRepo: source.repo,
		sourceBranch: source.branch
	};
	return attested(
		agent,
		knot,
		await knotProcedure<KnotWrite>(agent, knot, didOf(repo), SUBMIT_PATCH_NSID, { patch })
	);
};

// if the knot refuses the patch, erase the ticket again so there's no pull without a diff
export const openPull = async (
	agent: OAuthUserAgent,
	knot: KnotOrigin,
	repo: Did,
	prose: TicketProse,
	targetBranch: string,
	range: PatchRange,
	source: PatchSource
): Promise<CobRef> => {
	const ticket = await createTicket(agent, knot, repo, { ...prose, targetBranch });
	try {
		await createPatch(agent, knot, ticket.uri, range, source);
	} catch (cause) {
		await eraseTicket(agent, knot, ticket).catch(() => {});
		throw cause;
	}
	return ticket;
};

const MERGE_PATCH_NSID = nsidOf("org.tangled.review.mergePatch");

export const mergePull = async (
	agent: OAuthUserAgent,
	knot: KnotOrigin,
	patch: AtUri
): Promise<void> => {
	const { repo, rkey } = parseCanonicalResourceUri(patch);
	await knotProcedure(agent, knot, didOf(repo), MERGE_PATCH_NSID, { patch: rkey });
};

const DELETE_BRANCH_NSID = nsidOf("org.tangled.temp.git.deleteBranch");
const REPO_PUSH_NSID = nsidOf("sh.tangled.repo.push");

const mirrorPush = async (
	agent: OAuthUserAgent,
	bobbin: string,
	knot: string,
	nsid: Nsid,
	body: unknown,
	fetch: typeof globalThis.fetch
): Promise<void> => {
	const token = await mintServiceAuth(agent, {
		aud: serviceDidForHost(knot),
		// git write operations expect `sh.tangled.repo.push` lxm token
		lxm: REPO_PUSH_NSID
	});
	const response = await fetch(buildUrl(bobbin, nsid), {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			authorization: `Bearer ${token}`
		},
		body: JSON.stringify(body)
	});
	if (!response.ok) throw await toResponseError(response);
};

export const deleteBranch = (
	agent: OAuthUserAgent,
	bobbin: string,
	knot: string,
	input: { repo: string; branch: string },
	fetch: typeof globalThis.fetch = globalThis.fetch
): Promise<void> => mirrorPush(agent, bobbin, knot, DELETE_BRANCH_NSID, input, fetch);
