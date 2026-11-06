import type { Did } from "@atcute/lexicons";
import { createBobbinClient } from "#lib/api/client.ts";
import type { DiffStat } from "#lib/api/diff.ts";
import { listPatches } from "#lib/api/records.ts";
import { loadDiffStat } from "#lib/api/repoDiff.ts";
import type { ActivityPull } from "#lib/components/profile/types.ts";

const STAT_TIMEOUT_MS = 5_000;
const STAT_MAX_BYTES = 1024 * 1024;

export const loadPullStat = async (
	bobbinUrl: string,
	pull: ActivityPull
): Promise<DiffStat | undefined> => {
	const patches = await listPatches(
		createBobbinClient({ serviceUrl: bobbinUrl }),
		pull.uri
	).catch(() => undefined);
	const latest = patches?.items.at(-1)?.value;
	if (!latest) return undefined;
	return loadDiffStat(
		{ bobbinUrl, ssrDiffMaxBytes: STAT_MAX_BYTES },
		pull.repo.repoDid as Did,
		{ base: latest.base.oid, head: latest.head.oid, repo: latest.source?.repo },
		fetch,
		STAT_TIMEOUT_MS
	);
};
