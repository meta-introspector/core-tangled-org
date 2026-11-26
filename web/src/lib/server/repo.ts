import { error } from "@sveltejs/kit";
import { isDid, isHandle } from "@atcute/lexicons/syntax";
import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
import { gitTarget, requireGit, type GitTarget } from "#lib/api/gitclient.ts";
import { toHttpError } from "#lib/api/load.ts";
import type { RepoView } from "#lib/api/records.ts";
import { resolveActor, type ActorResolution } from "#lib/api/actorIdentity.ts";
import { didFromUri } from "#lib/api/uri.ts";
import { getConfig } from "#lib/server/config.ts";
import type { Fetch } from "#lib/fetch.ts";

export interface ResolvedRepo {
	ctx: BobbinContext;
	git: GitTarget;
	doc: ActorResolution["actor"];
	view: RepoView;
}

type RepoParamsEvent = {
	params: { handle?: string; repo?: string };
	fetch: Fetch;
};

export const resolveRepoView = async (ctx: BobbinContext, identifier: string, name: string) => {
	if (!isDid(identifier) && !isHandle(identifier)) error(404, "Not found");
	const { actor: doc, repo: view } = await resolveActor(ctx, identifier, name).catch((cause) =>
		toHttpError(cause, "Could not load repository")
	);
	if (!view) error(404, "Not found");
	return { doc, view };
};

export const resolveRepoViewFromParams = async (event: RepoParamsEvent) => {
	const config = getConfig();
	const ctx = createBobbinClient({ serviceUrl: config.bobbinUrl, fetch: event.fetch });
	const result = await resolveRepoView(ctx, event.params.handle ?? "", event.params.repo ?? "");
	return { ctx, ...result, config };
};

export const resolveRepoFromParams = async (event: RepoParamsEvent): Promise<ResolvedRepo> => {
	const { ctx, doc, view, config } = await resolveRepoViewFromParams(event);
	requireGit(view);
	const git = gitTarget(config, { uri: view.uri, repoDid: didFromUri(view.uri) }, event.fetch);

	return { ctx, git, doc, view };
};
