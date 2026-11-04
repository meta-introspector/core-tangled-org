import { repoRows } from "#lib/components/profile/PagedList.samples.ts";
import type { RepoSearchOutcome } from "#lib/components/search/repoSearch.ts";

export const searchOutcome: RepoSearchOutcome = { result: { items: repoRows(6) } };
