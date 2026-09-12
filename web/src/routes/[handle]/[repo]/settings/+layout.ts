import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { settle, stream } from "$lib/api/load";
import { getRepo } from "$lib/api/records";
import { loginWithReturn } from "$lib/auth/guards";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const resolved = Promise.resolve(parent.repo).then(async (repo) => ({
		repo,
		record: await getRepo(ctx, repo.uri)
	}));
	// handled early so a guard refusal cannot surface an unhandled rejection
	resolved.catch(() => {});

	const access = await parent.viewerAccess;
	if (!access.canPush) {
		if (!parent.auth) {
			redirect(302, loginWithReturn(event.url.pathname + event.url.search));
		}
		error(403, "You need push access to this repository to change its settings");
	}

	const { repo, record } = await resolved;
	return settle({
		access,
		repo,
		record,
		defaultBranch: stream(Promise.resolve(repo.defaultBranch))
	});
};
