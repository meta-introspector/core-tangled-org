import { createBobbinClient } from "#lib/api/client.ts";
import { REACTION_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { enrich, target } from "#lib/api/enrich.ts";
import type { ReactionListPage } from "#lib/api/reaction.ts";
import {
	groupsOfReactions,
	isReactionKind,
	withReactionAdded,
	withReactionRemoved,
	type KnownReaction,
	type ListedReactions,
	type ReactionGroup,
	type ReactionKind,
	type Reactor
} from "#lib/components/reaction/reactions.ts";
import type { LiveEvent } from "#lib/live/events.ts";
import { liveStream } from "#lib/live/stream.svelte.ts";

export interface ReactionsView {
	readonly reactions: ReactionGroup[];
	readonly subjectUri: string;
	readonly viewer: Reactor | null;
	readonly bobbinUrl: string | undefined;
	onlisted(): void;
}

// counts what the stream brings on top of the reactions passed in, until those change
export class LiveReactions {
	private static readonly listLimit = 100;

	arrivals = $state<Partial<Record<ReactionKind, number>>>({});
	#live = $state.raw<{ base: ReactionGroup[]; groups: ReactionGroup[] } | null>(null);
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- nothing renders from it
	#known = new Map<string, KnownReaction>();

	constructor(private readonly view: ReactionsView) {
		$effect(() => {
			const subject = view.subjectUri;
			this.#known.clear();
			return liveStream.on((event) => this.handle(event, subject));
		});
	}

	get groups(): ReactionGroup[] {
		return this.#live?.base === this.view.reactions ? this.#live.groups : this.view.reactions;
	}

	private set(groups: ReactionGroup[]) {
		this.#live = { base: this.view.reactions, groups };
	}

	private handle(event: LiveEvent, subject: string) {
		if (event.collection !== "org.tangled.feed.reaction") return;
		if (event.operation === "delete") this.removed(event);
		else if (event.operation === "create" && event.subject === subject) this.added(event);
	}

	private added(event: LiveEvent) {
		const kind = event.record?.reaction;
		if (typeof kind !== "string" || !isReactionKind(kind) || this.#known.has(event.uri)) return;
		const reactor = event.author;
		const viewer = this.view.viewer;
		this.#known.set(event.uri, { kind, did: reactor });
		this.set(
			withReactionAdded(this.groups, kind, reactor, viewer, {
				uri: event.uri,
				cid: event.cid
			})
		);
		if (reactor !== viewer?.did)
			this.arrivals = { ...this.arrivals, [kind]: (this.arrivals[kind] ?? 0) + 1 };
		void this.reconcile(event);
	}

	private removed(event: LiveEvent) {
		const gone = this.#known.get(event.uri);
		if (gone) {
			this.#known.delete(event.uri);
			this.set(withReactionRemoved(this.groups, gone.kind, gone.did, this.view.viewer?.did));
		} else if (this.groups.length && this.mayHold(event.did)) {
			void this.reconcile(event);
		}
	}

	// knot reactions live in the repo's account, the writer can't be read off a delete
	private mayHold(did: string) {
		return (
			this.view.subjectUri.startsWith(`at://${did}/`) ||
			did === liveStream.repoDid ||
			this.groups.some((group) => group.users.some((user) => user.did === did))
		);
	}

	private async reconcile(event: LiveEvent) {
		const bobbinUrl = this.view.bobbinUrl;
		if (!bobbinUrl) return;
		const subject = this.view.subjectUri;
		await event.indexed(bobbinUrl);
		const listed = await this.list(bobbinUrl, subject);
		if (!listed || subject !== this.view.subjectUri) return;
		this.#known = listed.known;
		this.view.onlisted();
		this.set(listed.groups);
	}

	// null when one page can't hold them all, its counts would come up short
	private list(bobbinUrl: string, subject: string): Promise<ListedReactions | null> {
		return enrich<ReactionListPage>(createBobbinClient({ serviceUrl: bobbinUrl }), {
			xrpc: "org.tangled.feed.listReactions",
			params: { subject, order: "asc", limit: LiveReactions.listLimit },
			enrich: [target(REACTION_AUTHOR_DOCS, ["items[].uri", "items[].value.x-tngl-editor"])]
		})
			.then(({ output, data }) =>
				output.items.length < LiveReactions.listLimit
					? groupsOfReactions(output.items, data, this.view.viewer?.did)
					: null
			)
			.catch(() => null);
	}
}
