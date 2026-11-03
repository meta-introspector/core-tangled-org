import { getContext, setContext } from "svelte";
import type { Did, Handle } from "@atcute/lexicons/syntax";
import { pinKeyOf, type PinnedKey } from "#lib/api/pinning.ts";
import type { RepoCardData } from "#lib/components/profile/types.ts";

const KEY = Symbol("pinnedEdit");

export class PinnedEdit {
	editing = $state(false);
	keys = $state<PinnedKey[]>([]);
	cards = $state<Record<string, RepoCardData>>({});
	saved = $state<PinnedKey[]>();
	suggesting = $state(false);

	constructor(
		private readonly identity: () => { did: Did; handle: Handle },
		private readonly access: () => boolean
	) {}

	get canPin() {
		return this.access();
	}

	get did() {
		return this.identity().did;
	}

	get handle() {
		return this.identity().handle;
	}

	remember(repositories: readonly RepoCardData[]) {
		for (const repo of repositories) this.cards[pinKeyOf(repo)] ??= repo;
	}

	// the overview's pins come from the page load, which a save doesn't rerun
	shown(loaded: RepoCardData[]): RepoCardData[] {
		if (!this.saved) return loaded;
		return this.saved.flatMap((key) => this.cards[key] ?? []);
	}
}

export const setPinnedEdit = (edit: PinnedEdit) => setContext(KEY, edit);

export const getPinnedEdit = () => getContext<PinnedEdit | undefined>(KEY);
