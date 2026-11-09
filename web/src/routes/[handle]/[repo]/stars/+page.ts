import { createBobbinClient } from "#lib/api/client.ts";
import { IdentityCache } from "#lib/api/identity.ts";
import { settle, stream } from "#lib/api/load.ts";
import { listStars } from "#lib/api/records.ts";
import { didFromUri } from "#lib/api/uri.ts";
import { offsetFor, pageCount, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

import type { ActorIdentifier, Did } from "@atcute/lexicons/syntax";

const LIMIT = 50;

export interface Starrer {
	did: Did;
	handle: ActorIdentifier;
	createdAt: string;
}

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const handle = decodeURIComponent(event.params.handle ?? "");
	const name = decodeURIComponent(event.params.repo ?? "");
	const repo = Promise.resolve(parent.repo);
	const page = pageParam(event.url);
	const offset = offsetFor(page, LIMIT);

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const resultPromise = repo.then(async (repo) => {
		const repoDid = repo.repoDid;
		if (!repoDid) return null;

		return listStars(ctx, repoDid, { limit: LIMIT, offset }).catch(() => null);
	});

	const total = resultPromise.then((res) => res?.total ?? 0);
	const pages = total.then((count) => pageCount(count, LIMIT));

	const starrers = resultPromise.then(async (result) => {
		const items = result?.items ?? [];
		const identity = new IdentityCache(ctx);
		return Promise.all(
			items.map(async (item): Promise<Starrer> => {
				const did = didFromUri(item.uri);
				const doc = await identity.resolve(did).catch(() => null);
				return { did, handle: doc?.handle ?? did, createdAt: item.value.createdAt };
			})
		);
	});

	return settle({
		meta: { title: `Stargazers · ${handle}/${name}` },
		page,
		total: stream(total),
		pageCount: stream(pages),
		starrers: stream(starrers)
	});
};
