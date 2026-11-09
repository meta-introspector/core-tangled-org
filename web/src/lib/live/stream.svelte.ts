import { type JetstreamEvent, JetstreamSubscription } from "@atcute/jetstream";
import { LiveEvent } from "#lib/live/events.ts";

export type LiveStatus = "idle" | "connecting" | "live" | "retrying";

type Handler = (event: LiveEvent) => void;

class LiveStream {
	private static readonly lingerMs = 30_000;
	// a reconnect replays from the last event, so seen events are dropped
	private static readonly seenLimit = 512;

	#status = $state<LiveStatus>("idle");
	#url = $state("");
	#repoDid = $state<string | undefined>();
	readonly #handlers = new Set<Handler>();
	readonly #seen = new Set<string>();
	#events: ReturnType<JetstreamSubscription[typeof Symbol.asyncIterator]> | undefined;
	#followers = 0;
	#lingerTimer: ReturnType<typeof setTimeout> | undefined;

	get status() {
		return this.#status;
	}

	get url() {
		return this.#url;
	}

	get repoDid() {
		return this.#repoDid;
	}

	follow(url: string): () => void {
		this.#followers += 1;
		clearTimeout(this.#lingerTimer);
		this.#lingerTimer = undefined;
		if (url !== this.#url) {
			this.#shut();
			this.#url = url;
		}
		if (!this.#events) this.#open();
		let left = false;
		return () => {
			if (left) return;
			left = true;
			this.#followers -= 1;
			if (this.#followers > 0) return;
			this.#lingerTimer = setTimeout(() => this.drop(), LiveStream.lingerMs);
		};
	}

	// knot records live in the repo's account, so a delete from it can touch anything on the page
	followRepo(did: string): () => void {
		this.#repoDid = did;
		return () => {
			if (this.#repoDid === did) this.#repoDid = undefined;
		};
	}

	drop() {
		if (this.#followers > 0) return;
		clearTimeout(this.#lingerTimer);
		this.#lingerTimer = undefined;
		this.#shut();
	}

	on(handler: Handler): () => void {
		this.#handlers.add(handler);
		return () => this.#handlers.delete(handler);
	}

	#shut() {
		const events = this.#events;
		this.#events = undefined;
		void events?.return();
		this.#status = "idle";
	}

	#open() {
		const subscription = new JetstreamSubscription({
			url: this.#url,
			wantedCollections: [...LiveEvent.collections],
			onConnectionOpen: () => {
				if (this.#events === events) this.#status = "live";
			},
			onConnectionClose: () => {
				if (this.#events === events) this.#status = "retrying";
			},
			ws: {
				// each tab picks its own first delay, so a restart doesn't bring them all back at once
				minReconnectionDelay: 1_000 + Math.random() * 1_000,
				maxReconnectionDelay: 60_000,
				reconnectionDelayGrowFactor: 2
			}
		});
		const events = subscription[Symbol.asyncIterator]();
		this.#events = events;
		this.#status = "connecting";
		void this.#read(events);
	}

	async #read(events: AsyncIterable<JetstreamEvent>) {
		for await (const raw of events) {
			const event = LiveEvent.from(raw);
			if (event && this.#firstSight(event)) this.#dispatch(event);
		}
	}

	#firstSight(event: LiveEvent) {
		if (this.#seen.has(event.key)) return false;
		this.#seen.add(event.key);
		if (this.#seen.size > LiveStream.seenLimit)
			this.#seen.delete(this.#seen.values().next().value!);
		return true;
	}

	#dispatch(event: LiveEvent) {
		for (const handler of this.#handlers) {
			try {
				handler(event);
			} catch (cause) {
				console.error("[live] a handler failed", cause);
			}
		}
	}
}

export const liveStream = new LiveStream();
