import type { Did } from "@atcute/lexicons/syntax";
import type { BobbinContext } from "./client";
import { items } from "./pagination";

// the appview guards every write on a repo with `repo:push`, which the owner always
// holds and everyone else earns through a collaborator record
export const resolvePushAccess = async (
	ctx: BobbinContext,
	repo: { ownerDid: string; repoDid?: string },
	viewerDid: string | undefined
): Promise<boolean> => {
	if (!viewerDid) return false;
	if (viewerDid === repo.ownerDid) return true;
	if (!repo.repoDid) return false;
	for await (const collaborator of items(ctx, "sh.tangled.repo.listCollaborators", {
		subject: repo.repoDid as Did,
		limit: 100
	})) {
		if (collaborator.subject === viewerDid) return true;
	}
	return false;
};
