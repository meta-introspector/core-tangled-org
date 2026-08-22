import type { Did } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "./client";
import { stream } from "./load";
import { availableKnots, availableSpindles } from "./repoCreationTargets";

interface RepoCreationParent {
	auth?: { did: string } | null;
	publicConfig: { bobbinUrl: string };
}

export const repoCreationOptions = (
	parent: RepoCreationParent,
	fetch: typeof globalThis.fetch
): { knots: Promise<string[]>; spindles: Promise<string[]> } => {
	if (!parent.auth?.did) {
		return { knots: Promise.resolve([]), spindles: Promise.resolve([]) };
	}
	const ctx = createBobbinClient({ serviceUrl: parent.publicConfig.bobbinUrl, fetch });
	const did = parent.auth.did as Did;
	return {
		knots: stream(availableKnots(ctx, did).catch(() => [])),
		spindles: stream(availableSpindles(ctx, did).catch(() => []))
	};
};
