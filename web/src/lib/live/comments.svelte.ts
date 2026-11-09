import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
import { loadCommentPage, type ThreadInput } from "#lib/components/comment/comments.ts";
import type { LiveEvent } from "#lib/live/events.ts";
import { liveStream } from "#lib/live/stream.svelte.ts";

export interface CommentThreadView {
	readonly subjectUri: string;
	readonly bobbinUrl: string | undefined;
	readonly viewerDid: string | undefined;
	// null when the comment isn't on screen
	cidOf(uri: string): string | undefined | null;
	upsert(input: ThreadInput): void;
	remove(uri: string): void;
}

// reads the newest page back from bobbin, so authors, moderation and reactions match a reload
export class LiveComments {
	private static readonly settleMs = 150;

	private wanted: string[] = [];
	private readonly bobbin: BobbinContext;
	private timer: ReturnType<typeof setTimeout> | undefined;
	private active = true;

	private constructor(
		private readonly thread: CommentThreadView,
		private readonly subject: string,
		private readonly bobbinUrl: string
	) {
		this.bobbin = createBobbinClient({ serviceUrl: bobbinUrl });
	}

	static follow(thread: CommentThreadView) {
		$effect(() => {
			const { subjectUri, bobbinUrl } = thread;
			if (!subjectUri || !bobbinUrl) return;
			return new LiveComments(thread, subjectUri, bobbinUrl).start();
		});
	}

	private start() {
		const off = liveStream.on((event) => this.handle(event));
		return () => {
			this.active = false;
			clearTimeout(this.timer);
			off();
		};
	}

	private handle(event: LiveEvent) {
		if (event.collection !== "org.tangled.feed.comment") return;
		if (event.operation === "delete") {
			if (this.thread.cidOf(event.uri) !== null) this.thread.remove(event.uri);
			return;
		}
		if (event.subject !== this.subject || this.thread.cidOf(event.uri) === event.cid) return;
		void event.indexed(this.bobbinUrl).then(() => this.queue(event.uri));
	}

	private queue(uri: string) {
		if (!this.active) return;
		this.wanted.push(uri);
		clearTimeout(this.timer);
		this.timer = setTimeout(() => void this.fetch(), LiveComments.settleMs);
	}

	private async fetch() {
		const uris = this.wanted;
		this.wanted = [];
		const page = await loadCommentPage(this.bobbin, this.subject, this.thread.viewerDid).catch(
			() => null
		);
		if (!this.active || !page) return;
		for (const input of page.inputs) {
			const { uri, cid } = input.comment;
			if (uris.includes(uri) && this.thread.cidOf(uri) !== cid) this.thread.upsert(input);
		}
	}
}
