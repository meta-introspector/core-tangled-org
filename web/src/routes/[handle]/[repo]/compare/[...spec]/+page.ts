import { requireGit } from "#lib/api/gitclient.ts";
import { settle, stream } from "#lib/api/load.ts";
import { loadCompare, parseCompareSpec } from "#lib/api/repoCompare.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = stream(Promise.resolve(parent.repo).then(requireGit));
	const handle = decodeURIComponent(event.params.handle ?? "");
	const name = decodeURIComponent(event.params.repo ?? "");
	const spec = parseCompareSpec(event.params.spec ?? "");
	const base = spec?.base ?? event.url.searchParams.get("base") ?? "";
	const head = spec?.head ?? event.url.searchParams.get("head") ?? "";

	return settle({
		repo,
		compare: stream(
			repo.then((info) =>
				loadCompare({
					config: parent.publicConfig,
					repo: info,
					base,
					head,
					fetch: event.fetch
				})
			)
		),
		meta: {
			noindex: true,
			title:
				base && head
					? `Comparing ${base}...${head} · ${handle}/${name}`
					: `Compare · ${handle}/${name}`
		}
	});
};
