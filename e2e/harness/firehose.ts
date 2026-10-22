import { ComAtprotoSyncSubscribeRepos } from "@atcute/atproto";
import { FirehoseError, FirehoseSubscription, type MessageOf } from "@atcute/firehose";
import { WebSocket } from "undici";

import { config } from "./config";
import { Frames } from "./frames";
import { dispatcher } from "./net";

type Action = "create" | "update" | "delete";
interface Seen {
	id: number;
	action: Action;
	cid?: string;
	// a tid, so plain string compare orders it by time
	rev: string;
	at: number;
}
type Message = MessageOf<typeof ComAtprotoSyncSubscribeRepos.mainSchema>;

const BUDGET = 10_000;
const isAction = (action: string): action is Action =>
	action === "create" || action === "update" || action === "delete";
const told = (seen: Seen) => `${seen.action}${seen.cid ? ` ${seen.cid}` : ""} #${seen.id}`;

// the subscription makes its own sockets, so the stack's dns and dev ca ride in on a subclass
class Dispatched extends WebSocket {
	constructor(url: string | URL, protocols?: string | string[]) {
		super(url, { protocols, dispatcher });
	}
}

export class Firehose extends Frames<Seen> {
	private stopper?: AbortController;
	private last = -1;
	private stopped = true;
	private downSince?: number;
	private lastWords = "";
	private lost = "";

	constructor(
		private name: string,
		private base: string
	) {
		super();
	}

	async start() {
		if (!this.stopped) return;
		this.stopped = false;
		const stopper = (this.stopper = new AbortController());
		const service = this.base.replace(/^http/, "ws");
		const url = `${service}/xrpc/${ComAtprotoSyncSubscribeRepos.mainSchema.nsid}`;
		await new Promise<void>((open, fail) => {
			let up = false;
			const timer = setTimeout(
				() => fail(new Error(`${url} would not open within ${BUDGET / 1000}s`)),
				BUDGET
			);
			const subscription = new FirehoseSubscription({
				service,
				nsid: ComAtprotoSyncSubscribeRepos.mainSchema,
				// both servers replay strictly after the cursor, unlike hydrant's inclusive id
				params: () => (this.last < 0 ? {} : { cursor: this.last }),
				signal: stopper.signal,
				ws: {
					WebSocket: Dispatched,
					minReconnectionDelay: 250,
					maxReconnectionDelay: 2_000
				},
				onConnectionOpen: () => {
					up = true;
					clearTimeout(timer);
					this.downSince = undefined;
					open();
				},
				onConnectionError: () => {
					this.downSince ??= Date.now();
					this.lastWords = `${url} would not open`;
					if (up) return;
					clearTimeout(timer);
					fail(new Error(this.lastWords));
				},
				onConnectionClose: (event) => {
					if (this.stopped) return;
					this.downSince ??= Date.now();
					this.lastWords ||= `close ${event.code} ${event.reason}`.trim();
					// no first seq means there is no safe cursor to recover the gap from
					if (this.last < 0)
						this.lost = "disconnected before the first cursor, frames may be missing";
					this.wake();
				},
				onError: (cause) => this.unreadable(cause)
			});
			void this.read(subscription);
		}).catch((cause) => {
			this.stop();
			throw cause;
		});
	}

	stop() {
		this.stopped = true;
		this.stopper?.abort();
		this.wake();
	}

	mark() {
		return this.last;
	}

	private describe(since: number) {
		const parts = [`the watcher is at #${this.last}`];
		if (since < this.forgotUpTo) parts.push(`it forgot frames up to #${this.forgotUpTo}`);
		if (this.downSince !== undefined) {
			const down = ((Date.now() - this.downSince) / 1000).toFixed(1);
			parts.push(
				`it has been disconnected for ${down}s (${this.lastWords || "no reason given"})`
			);
		} else if (this.lastWords) parts.push(this.lastWords);
		if (this.lost) parts.push(this.lost);
		return parts.join(", ");
	}

	private unreadable(cause: unknown) {
		this.lost =
			cause instanceof FirehoseError
				? `${this.name} said ${cause.error}: ${cause.message}`
				: `could not read a frame: ${(cause as Error).message}`;
		this.wake();
	}

	private async read(messages: AsyncIterable<Message>) {
		try {
			for await (const message of messages) {
				try {
					this.take(message);
				} catch (cause) {
					this.unreadable(cause);
				}
			}
		} catch (cause) {
			if (!this.stopped) this.unreadable(cause);
		}
	}

	private take(message: Message) {
		if (message.$type === "com.atproto.sync.subscribeRepos#info") {
			this.lastWords = `${this.name} said ${message.name}: ${message.message}`;
			if (message.name === "OutdatedCursor") this.lost = this.lastWords;
			this.wake();
			return;
		}
		if (message.seq <= this.last) return;
		if (message.$type === "com.atproto.sync.subscribeRepos#commit") {
			if (message.tooBig && message.ops.length === 0)
				this.lost = `commit #${message.seq} for ${message.repo} is tooBig and has no ops`;
			for (const op of message.ops) {
				if (!isAction(op.action))
					throw new Error(`commit #${message.seq} has an invalid op for ${op.path}`);
				if (op.action !== "delete" && !op.cid)
					throw new Error(`commit #${message.seq} has no cid for ${op.path}`);
				this.append(`at://${message.repo}/${op.path}`, {
					id: message.seq,
					action: op.action,
					cid: op.cid?.$link,
					rev: message.rev,
					at: Date.now()
				});
			}
		}
		this.last = message.seq;
		this.lastWords = "";
		this.wake();
	}

	async check({ uri, cid }: { uri: string; cid?: string }, action?: Action, since = -1) {
		const wanted = cid === undefined ? "delete" : (action ?? "create or update");
		const what = `${this.name}'s firehose should announce ${wanted} of ${uri}${cid ? ` at ${cid}` : ""}`;
		const deadline = Date.now() + BUDGET;
		for (;;) {
			if (this.stopped)
				throw new Error(`${what} but this process never opened it or stopped it`);
			const frames = this.seen(uri).filter((frame) => frame.id > since);
			const newest = frames.at(-1);
			if (
				newest &&
				newest.cid === cid &&
				(cid === undefined
					? newest.action === "delete"
					: newest.action !== "delete" && (!action || newest.action === action))
			)
				return newest;
			const after = since < 0 ? "since the watcher opened" : `after #${since}`;
			const said = frames.length
				? `${after} it announced ${frames.slice(-5).map(told).join(", ")}`
				: `it announced nothing for that uri ${after}`;
			const left = deadline - Date.now();
			if (left <= 0)
				throw new Error(
					`${what}, gave up after ${BUDGET / 1000}s: ${said}, ${this.describe(since)}`
				);
			await this.changed(left);
		}
	}
}

export const knotFirehose = new Firehose("knot", config.knotUrl);
export const pdsFirehose = new Firehose("pds", config.pdsUrl);
