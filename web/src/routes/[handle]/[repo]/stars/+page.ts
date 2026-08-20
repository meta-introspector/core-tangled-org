import { createBobbinClient } from "$lib/api/client";
import { IdentityCache } from "$lib/api/identity";
import { stream } from "$lib/api/load";
import { listStars } from "$lib/api/records";
import { didFromUri } from "$lib/api/uri";
import type { PageLoad } from "./$types";

const LIMIT = 50;

export interface Starrer {
	did: string;
	handle: string;
	createdAt: string;
}

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const starrers = repo.then(async (repo) => {
		const repoDid = repo.repoDid;

		// no repoDid means bobbin never indexed this repo, so there is nothing to list
		if (!repoDid) {
			return [] as Starrer[];
		}

		// TODO: paginate
		const result = await listStars(ctx, repoDid, { limit: LIMIT }).catch(() => null);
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

	return { starrers: stream(starrers) };
};
