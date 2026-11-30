import type { Handle } from "@atcute/lexicons/syntax";
import { jsonGet } from "#lib/api/_request.ts";
import { ClientResponseError, createBobbinClient } from "#lib/api/client.ts";
import type * as View from "#lib/api/lexicons/types/org/tangled/temp/repo/getRepoView.ts";
import type { RepoView } from "#lib/api/records.ts";
import type { Fetch } from "#lib/fetch.ts";

export type RepoViewParams = View.$params;
export type RepoViewData = Pick<View.$output, "source" | "viewer" | "repoPds"> & {
	owner: View.Owner;
	repo: RepoView;
	counts: View.Counts;
	public: boolean;
	complete: boolean;
};

type RepoViewResult = RepoViewData | { redirect: Handle };

export const getRepoView = async (
	serviceUrl: string,
	fetch: Fetch,
	params: RepoViewParams
): Promise<RepoViewResult> => {
	const result = await jsonGet<RepoViewResult>(
		createBobbinClient({
			serviceUrl,
			fetch: params.viewer
				? fetch
				: (input, init) => fetch(input, { ...init, credentials: "omit" })
		}),
		"org.tangled.temp.repo.getRepoView",
		{ ...params }
	);
	if ("redirect" in result) return { redirect: result.redirect };
	const member = result.viewer?.role === "owner" || result.viewer?.role === "collaborator";
	if (result.public !== true && !(result.public === false && params.viewer && member)) {
		throw new ClientResponseError({
			status: 404,
			data: { error: "RecordNotFound", message: "Not found" }
		});
	}
	return result;
};
