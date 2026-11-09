import { invalidate } from "$app/navigation";
import type { LiveEvent, RepoChange } from "#lib/live/events.ts";

export class LiveRefresher {
	private static readonly settleMs = 250;

	private readonly pending = new Set<string>();
	private timer: ReturnType<typeof setTimeout> | undefined;
	private stopped = false;

	constructor(private readonly bobbinUrl: string) {}

	apply(event: LiveEvent, change: RepoChange) {
		void event.indexed(this.bobbinUrl).then(() => this.add(change.dependencies));
	}

	stop() {
		this.stopped = true;
		clearTimeout(this.timer);
		this.pending.clear();
	}

	private add(keys: string[]) {
		if (this.stopped) return;
		for (const key of keys) this.pending.add(key);
		clearTimeout(this.timer);
		this.timer = setTimeout(() => this.flush(), LiveRefresher.settleMs);
	}

	private flush() {
		const keys = [...this.pending];
		this.pending.clear();
		for (const key of keys) void invalidate(key);
	}
}
