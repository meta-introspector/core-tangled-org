import type { CommitEvent, JetstreamEvent } from "@atcute/jetstream";
import type { Did } from "@atcute/lexicons";
import type { Records } from "@atcute/lexicons/ambient";
import { awaitDeletedRecord, awaitRecord } from "#lib/api/awaitRecord.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import type { RawCid, RawResourceUri } from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import { LiveDependency } from "#lib/live/keys.ts";

export type LiveCollection = (typeof LiveEvent.collections)[number];

export type LiveOperation = CommitEvent["commit"]["operation"];

type LiveRecord = Record<string, unknown>;

const isRecord = (value: unknown): value is LiveRecord =>
	typeof value === "object" && value !== null && !Array.isArray(value);

export class RepoChange {
	private constructor(
		readonly tickets: boolean,
		readonly comments: boolean,
		readonly refs: boolean,
		readonly ticket?: string
	) {}

	static ticketListed(uri: string) {
		return new RepoChange(true, false, false, uri);
	}

	static ticketOnly(uri: string) {
		return new RepoChange(false, false, false, uri);
	}

	static commentCounts() {
		return new RepoChange(false, true, false);
	}

	static refsMoved() {
		return new RepoChange(false, false, true);
	}

	get dependencies(): string[] {
		return [
			...(this.tickets ? [LiveDependency.counts, LiveDependency.tickets] : []),
			...(this.comments ? [LiveDependency.comments] : []),
			...(this.refs ? [LiveDependency.refs] : []),
			...(this.ticket ? LiveDependency.ofTicket(rkeyFromUri(this.ticket)) : [])
		];
	}
}

export class LiveEvent {
	static readonly collections = [
		"org.tangled.track.ticket",
		"org.tangled.review.patch",
		"org.tangled.feed.comment",
		"org.tangled.feed.reaction",
		"org.tangled.git.refs"
	] as const satisfies readonly (keyof Records)[];

	private constructor(
		readonly did: Did,
		readonly timeUs: number,
		readonly collection: LiveCollection,
		readonly operation: LiveOperation,
		readonly rkey: string,
		readonly cid: string | undefined,
		readonly record: LiveRecord | undefined
	) {}

	static from(event: JetstreamEvent): LiveEvent | null {
		if (event.kind !== "commit") return null;
		const { commit } = event;
		const collection = LiveEvent.collections.find((known) => known === commit.collection);
		if (!collection) return null;
		const written = commit.operation === "delete" ? undefined : commit;
		return new LiveEvent(
			event.did,
			event.time_us,
			collection,
			commit.operation,
			commit.rkey,
			written?.cid,
			written?.record
		);
	}

	get uri(): string {
		return `at://${this.did}/${this.collection}/${this.rkey}`;
	}

	get key(): string {
		return `${this.operation} ${this.uri} ${this.cid ?? ""}`;
	}

	// knot records name the repo, the writer is in the editor field
	get author(): string {
		return this.string("x-tngl-editor") ?? this.did;
	}

	get subject(): string | undefined {
		const subject = this.record?.subject;
		return isRecord(subject) && typeof subject.uri === "string" ? subject.uri : undefined;
	}

	changeFor(repoDid: string): RepoChange | null {
		const own = this.did === repoDid;
		const ticket = (rkey: string) => `at://${repoDid}/org.tangled.track.ticket/${rkey}`;
		switch (this.collection) {
			case "org.tangled.track.ticket":
				return own ? RepoChange.ticketListed(this.uri) : null;
			case "org.tangled.review.patch": {
				const rkey = this.string("ticket");
				return own && rkey ? RepoChange.ticketOnly(ticket(rkey)) : null;
			}
			case "org.tangled.feed.comment":
				// a deleted knot comment has no subject left, but it lived in this repo
				return this.subject?.startsWith(ticket("")) || (own && this.operation === "delete")
					? RepoChange.commentCounts()
					: null;
			case "org.tangled.feed.reaction":
				return null;
			case "org.tangled.git.refs":
				return own ? RepoChange.refsMoved() : null;
		}
	}

	// bobbin follows the same stream, a read before it has the record would miss it
	async indexed(bobbinUrl: string): Promise<void> {
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
		const uri = this.uri as RawResourceUri;
		try {
			if (this.operation === "delete") await awaitDeletedRecord(ctx, uri);
			else await awaitRecord(ctx, { uri, cid: this.cid as RawCid | undefined });
		} catch {
			// a failed wait still refreshes, the read is at worst as stale as before
		}
	}

	private string(key: string): string | undefined {
		const value = this.record?.[key];
		return typeof value === "string" ? value : undefined;
	}
}
