import { isDid, type Did as RawDid } from "@atcute/lexicons/syntax";
import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { IdentityCache } from "#lib/api/identity.ts";
import { collect } from "#lib/api/pagination.ts";
import { didOf, type Did } from "#lib/api/syntax.ts";

export type CollaboratorStanding = "owner" | "collaborator";

export interface CollaboratorView {
	did: Did;
	handle: string;
	standing: CollaboratorStanding;
	since?: string;
}

const MAX_COLLABORATORS = 200;

export const listCollaborators = async (
	ctx: BobbinContext,
	repo: { ownerDid: RawDid; repoDid?: string },
	init?: XrpcRequestInit
): Promise<CollaboratorView[]> => {
	const identities = new IdentityCache(ctx);
	const ownerDid = didOf(repo.ownerDid);
	const rows: Omit<CollaboratorView, "handle">[] = [{ did: ownerDid, standing: "owner" }];

	if (repo.repoDid) {
		const subject = didOf(repo.repoDid);
		const page = { ...init, max: MAX_COLLABORATORS };
		const accepted = await collect(
			ctx,
			"org.tangled.repo.listCollaborators",
			{ subject, limit: 100 },
			page
		);
		const seen = new Set([ownerDid]);
		for (const item of accepted) {
			if (!isDid(item.subject)) continue;
			const did = didOf(item.subject);
			if (seen.has(did)) continue;
			seen.add(did);
			rows.push({
				did,
				standing: "collaborator",
				since: item.effectiveSince
			});
		}
	}

	const named: CollaboratorView[] = [];
	for (const row of rows) {
		const handle = await identities
			.resolve(row.did, init)
			.then((doc) => doc.handle)
			.catch(() => row.did);
		named.push({ ...row, handle });
	}
	return named;
};
