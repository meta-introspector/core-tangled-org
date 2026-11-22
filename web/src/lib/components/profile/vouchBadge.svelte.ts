import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
import { listNetworkVouches, type NetworkVouchItem } from "#lib/api/graph.ts";
import { getAuth, type Auth } from "#lib/auth.svelte.ts";
import { vouchBadgeState } from "#lib/components/profile/vouchRelationship.ts";

interface PendingActor {
	resolve: (vouches: NetworkVouchItem[]) => void;
	reject: (cause: unknown) => void;
}

class VouchBatch {
	readonly #ctx;
	readonly #cache = new Map<string, Promise<NetworkVouchItem[]>>();
	readonly #pending = new Map<string, PendingActor>();
	#scheduled = false;

	constructor(auth: Auth, agent: NonNullable<Auth["agent"]>) {
		this.#ctx = createAuthenticatedBobbinClient(auth, agent);
	}

	request(actor: string): Promise<NetworkVouchItem[]> {
		const cached = this.#cache.get(actor);
		if (cached) return cached;
		const pending = new Promise<NetworkVouchItem[]>((resolve, reject) => {
			this.#pending.set(actor, { resolve, reject });
		});
		this.#cache.set(actor, pending);
		if (!this.#scheduled) {
			this.#scheduled = true;
			queueMicrotask(() => void this.#flush());
		}
		return pending;
	}

	async #flush(): Promise<void> {
		this.#scheduled = false;
		const pending = new Map(this.#pending);
		this.#pending.clear();
		try {
			const { items } = await listNetworkVouches(this.#ctx, [...pending.keys()]);
			for (const [actor, subscriber] of pending) subscriber.resolve(items[actor] ?? []);
		} catch (cause) {
			for (const [actor, subscriber] of pending) {
				this.#cache.delete(actor);
				subscriber.reject(cause);
			}
		}
	}
}

let active: { key: string; agent: Auth["agent"]; batch: VouchBatch } | null = null;

const batchFor = (auth: Auth, viewer: string, agent: NonNullable<Auth["agent"]>): VouchBatch => {
	const key = `${auth.bobbinUrl}\u0000${viewer}`;
	if (active?.key === key && active.agent === agent) return active.batch;
	active = { key, agent, batch: new VouchBatch(auth, agent) };
	return active.batch;
};

export const networkVouchesFor = (
	auth: Auth | undefined,
	actor: string
): Promise<readonly NetworkVouchItem[]> =>
	auth?.currentDid && auth.agent
		? batchFor(auth, auth.currentDid, auth.agent).request(actor)
		: Promise.resolve([]);

export const createVouchBadge = (
	actor: () => string,
	preview: () => readonly NetworkVouchItem[] | undefined
) => {
	const auth = getAuth() as Auth | undefined;
	let loading = $state(false);
	let vouches = $state<readonly NetworkVouchItem[]>([]);

	$effect(() => {
		const subject = actor();
		const supplied = preview();
		const viewer = auth?.currentDid;
		const agent = auth?.agent;
		if (supplied) {
			vouches = supplied;
			loading = false;
			return;
		}
		if (!auth || !viewer || !agent || viewer === subject) {
			vouches = [];
			loading = false;
			return;
		}
		let current = true;
		loading = true;
		void networkVouchesFor(auth, subject)
			.then((items) => {
				if (current) vouches = items;
			})
			.catch(() => {
				if (current) vouches = [];
			})
			.finally(() => {
				if (current) loading = false;
			});
		return () => {
			current = false;
		};
	});

	return {
		get loading() {
			return loading;
		},
		get state() {
			const viewer = auth?.currentDid;
			return viewer && viewer !== actor()
				? vouchBadgeState({ viewer, actor: actor(), vouches })
				: null;
		}
	};
};
