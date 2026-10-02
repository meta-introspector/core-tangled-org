import {
	parseCanonicalResourceUri,
	type CanonicalResourceUri,
	type Did,
	type Nsid
} from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { mintServiceAuth, serviceDidForHost } from "$lib/auth/agent";
import { createCob, knotProcedure, type CobRef } from "$lib/api/cob";
import { createTicket, eraseTicket, type TicketProse } from "$lib/api/ticket";
import { buildUrl, toResponseError } from "$lib/api/_request";
import type { PatchRecord } from "$lib/api/records";

const PATCH_COLLECTION = "org.tangled.review.patch" as Nsid;

export interface PatchRange {
	base: string;
	head: string;
}

// both commits have to be in the target repo already, so fork pulls don't work yet
export const createPatch = (
	agent: OAuthUserAgent,
	knot: URL,
	ticket: CanonicalResourceUri,
	{ base, head }: PatchRange
): Promise<CobRef> => {
	const { repo, rkey } = parseCanonicalResourceUri(ticket);
	const record: PatchRecord = {
		$type: "org.tangled.review.patch",
		ticket: rkey,
		base: { oid: base },
		head: { oid: head },
		createdAt: new Date().toISOString()
	};
	return createCob(agent, knot, repo, PATCH_COLLECTION, record);
};

// if the knot refuses the patch, erase the ticket again so there's no pull without a diff
export const openPull = async (
	agent: OAuthUserAgent,
	knot: URL,
	repo: Did,
	prose: TicketProse,
	targetBranch: string,
	range: PatchRange
): Promise<CobRef> => {
	const ticket = await createTicket(agent, knot, repo, prose, targetBranch);
	try {
		await createPatch(agent, knot, ticket.uri, range);
	} catch (cause) {
		await eraseTicket(agent, knot, ticket).catch(() => {});
		throw cause;
	}
	return ticket;
};

const PULL_MERGE_NSID = "sh.tangled.repo.pull.merge";

export const mergePull = async (
	agent: OAuthUserAgent,
	knot: URL,
	patch: CanonicalResourceUri
): Promise<void> => {
	const { repo, rkey } = parseCanonicalResourceUri(patch);
	await knotProcedure(agent, knot, repo, PULL_MERGE_NSID, { rkey });
};

const DELETE_BRANCH_NSID = "org.tangled.temp.git.deleteBranch";
const REPO_PUSH_NSID = "sh.tangled.repo.push";

const mirrorPush = async (
	agent: OAuthUserAgent,
	bobbin: string,
	knot: string,
	nsid: string,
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
