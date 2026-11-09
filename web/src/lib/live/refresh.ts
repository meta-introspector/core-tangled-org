import { invalidate } from "$app/navigation";
import type { LiveEvent, RepoChange } from "#lib/live/events.ts";
import { LiveDependency } from "#lib/live/keys.ts";

export class LiveRefresher {
	private static readonly settleMs = 250;
	// the mirror fetches pushed commits after the refs record lands, so git views reload again
	private static readonly refsRecheckMs = 3_000;

	private readonly pending = new Set<string>();
	private timer: ReturnType<typeof setTimeout> | undefined;
	private recheck: ReturnType<typeof setTimeout> | undefined;
	private stopped = false;

	constructor(private readonly bobbinUrl: string) {}

	apply(event: LiveEvent, change: RepoChange) {
		void event.indexed(this.bobbinUrl).then(() => this.add(change.dependencies));
		if (change.refs)
			this.recheck = setTimeout(
				() => this.add([LiveDependency.refs]),
				LiveRefresher.refsRecheckMs
			);
	}

	stop() {
		this.stopped = true;
		clearTimeout(this.timer);
		clearTimeout(this.recheck);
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
