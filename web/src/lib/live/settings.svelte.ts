import { browser } from "$app/env";

export interface LiveChoice {
	enabled: boolean;
	url: string;
}

export class LiveSettings {
	private static readonly storageKey = "tangled:live-stream";

	enabled = $state(true);
	url = $state("");

	constructor() {
		if (browser) this.load();
	}

	static problemWith(url: string): string | null {
		const trimmed = url.trim();
		if (trimmed === "") return null;
		const protocol = URL.parse(trimmed)?.protocol;
		return protocol === "wss:" || protocol === "ws:" ? null : "Use a ws:// or wss:// address.";
	}

	save(next: LiveChoice) {
		this.enabled = next.enabled;
		this.url = next.url.trim();
		try {
			localStorage.setItem(
				LiveSettings.storageKey,
				JSON.stringify({ enabled: this.enabled, url: this.url })
			);
		} catch {
			// private browsing can refuse storage, the choice then lasts the visit
		}
	}

	private load() {
		try {
			const parsed: unknown = JSON.parse(
				localStorage.getItem(LiveSettings.storageKey) ?? "null"
			);
			if (typeof parsed !== "object" || parsed === null) return;
			const { enabled, url } = parsed as Partial<LiveChoice>;
			if (typeof enabled === "boolean") this.enabled = enabled;
			if (typeof url === "string") this.url = url.trim();
		} catch {
			// unreadable storage keeps the defaults
		}
	}
}

export const liveSettings = new LiveSettings();
