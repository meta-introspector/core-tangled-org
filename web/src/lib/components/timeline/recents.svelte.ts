import { createBobbinClient } from "#lib/api/client.ts";
import { getAuth, type Auth } from "#lib/auth.svelte.ts";
import {
	listRecents,
	rememberVisit,
	syncRecents,
	type Pocket,
	type RecentVisit
} from "#lib/components/timeline/recents.ts";
import type { RecentItemData } from "#lib/components/timeline/types.ts";

const pocketOf =
	(auth: Auth): Pocket =>
	(did) => {
		const agent = auth.agent;
		return agent && auth.currentDid === did
			? createBobbinClient({ serviceUrl: auth.bobbinUrl, agent })
			: null;
	};

/** records the page as a recent once its data lands, for whoever is signed in */
export const trackVisit = (visit: () => Promise<RecentVisit | null>) => {
	const auth = getAuth();
	const pocket = pocketOf(auth);
	$effect(() => {
		const did = auth.currentDid;
		if (!did) return;
		visit().then(
			(seen) => seen && rememberVisit(did, seen, pocket),
			() => {}
		);
	});
};

/** this browser's recents at once, then the account's list from pocket merged in */
export const loadRecents = () => {
	const auth = getAuth();
	const pocket = pocketOf(auth);
	let items = $state<RecentItemData[]>();
	$effect(() => {
		const did = auth.currentDid;
		if (!did) {
			items = [];
			return;
		}
		items = listRecents(did);
		if (!auth.agent) return;
		let live = true;
		syncRecents(pocket, did).then(
			(merged) => {
				if (live) items = merged;
			},
			() => {}
		);
		return () => {
			live = false;
		};
	});
	return {
		get items() {
			return items;
		}
	};
};
