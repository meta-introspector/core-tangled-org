import { settle, stream } from "#lib/api/load.ts";
import { requireGit } from "#lib/api/gitclient.ts";
import { loadCompose } from "#lib/api/pullCompose.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = stream(Promise.resolve(parent.repo).then(requireGit));
	const handle = decodeURIComponent(event.params.handle ?? "");
	const name = decodeURIComponent(event.params.repo ?? "");

	return settle({
		repo,
		compose: stream(
			loadCompose({
				config: parent.publicConfig,
				repo,
				viewer: parent.auth,
				params: event.url.searchParams,
				fetch: event.fetch
			})
		),
		meta: { noindex: true, title: `New pull · ${handle}/${name}` }
	});
};
