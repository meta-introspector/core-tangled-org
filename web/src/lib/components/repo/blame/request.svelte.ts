import type { ResourceUri } from "@atcute/lexicons";
import type { Did } from "@atcute/lexicons/syntax";
import { blameFor, hydrateBlameAuthors } from "$lib/api/blame";
import { createBobbinClient } from "$lib/api/client";
import { errorMessage } from "$lib/api/load";
import type { Blame } from "$lib/components/repo/blame/types";

export interface BlameSource {
	bobbinUrl: string;
	repo: ResourceUri;
	// the mirror stores repos under bobbin's repo did, not the owner's; absent
	// when bobbin never indexed the repo, and then only the knot can answer
	repoDid?: Did;
}

interface BlameOptions {
	enabled: () => boolean;
	source: () => BlameSource | undefined;
	ref: () => string | undefined;
	path: () => string | undefined;
}

export const createBlame = (options: BlameOptions) => {
	let runs = $state<Blame | undefined>();
	let loading = $state(false);
	let error = $state<string | null>(null);
	let loadedKey: string | undefined;

	$effect(() => {
		const enabled = options.enabled();
		const source = options.source();
		const ref = options.ref();
		const path = options.path();
		if (!enabled || !source || !ref || !path) {
			loading = false;
			error = null;
			return;
		}
		const key = JSON.stringify([source.bobbinUrl, source.repo, source.repoDid, ref, path]);
		if (loadedKey === key && runs !== undefined) return;
		loadedKey = key;

		const controller = new AbortController();
		const { signal } = controller;
		const ctx = createBobbinClient({ serviceUrl: source.bobbinUrl, fetch: globalThis.fetch });
		runs = undefined;
		loading = true;
		error = null;

		blameFor(ctx, source, ref, path, { signal })
			.then((found) => {
				if (signal.aborted) return;
				runs = found;
				loading = false;
				hydrateBlameAuthors(found, ctx)
					.then((hydrated) => {
						if (!signal.aborted) runs = hydrated;
					})
					.catch(() => {});
			})
			.catch((cause: unknown) => {
				if (signal.aborted) return;
				runs = undefined;
				loading = false;
				error = errorMessage(cause, "Could not load blame.");
			});

		return () => controller.abort();
	});

	return {
		get runs() {
			return runs;
		},
		get loading() {
			return loading;
		},
		get error() {
			return error;
		}
	};
};
