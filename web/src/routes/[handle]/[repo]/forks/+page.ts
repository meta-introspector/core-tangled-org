import { createBobbinClient } from "#lib/api/client.ts";
import { settle, stream } from "#lib/api/load.ts";
import { fetchForksPage } from "#lib/components/profile/pages.ts";
import { offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

const LIMIT = 50;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const handle = decodeURIComponent(event.params.handle ?? "");
	const name = decodeURIComponent(event.params.repo ?? "");
	const page = pageParam(event.url);
	const offset = offsetFor(page, LIMIT);

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const result = Promise.resolve(parent.repo).then(async ({ repoDid }) => {
		if (!repoDid) return null;
		return fetchForksPage(ctx, { repoDid, offset, limit: LIMIT }).catch(() => null);
	});

	return settle({
		meta: { title: `Forks · ${handle}/${name}` },
		page,
		total: stream(result.then((res) => res?.total ?? 0)),
		pageCount: stream(result.then((res) => pageCount(res?.total ?? 0, LIMIT))),
		forks: stream(result.then((res) => res?.items ?? []))
	});
};
