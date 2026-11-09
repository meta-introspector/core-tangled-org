export class LiveDependency {
	static readonly counts = "tangled:live:counts";
	static readonly tickets = "tangled:live:tickets";
	static readonly comments = "tangled:live:comments";
	static readonly refs = "tangled:live:refs";

	static issue(rkey: string) {
		return `tangled:issue:${rkey}`;
	}

	static pull(rkey: string) {
		return `tangled:pull:${rkey}`;
	}

	static ofTicket(rkey: string) {
		return [LiveDependency.issue(rkey), LiveDependency.pull(rkey)];
	}
}
