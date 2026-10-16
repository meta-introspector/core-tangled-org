import type { ListEmailItem } from "#lib/api/emails.ts";

const EMAIL_VERIFIED_KEY = "tangled.email.verified";

// broadcast verification across tabs via storage events
export interface EmailVerificationChannel {
	announce: (email: string) => void;
	subscribe: (onVerified: () => void) => () => void;
}

const defaultVerificationChannel: EmailVerificationChannel = {
	announce: (email) => {
		if (typeof localStorage === "undefined") return;
		try {
			localStorage.setItem(EMAIL_VERIFIED_KEY, email);
		} catch {
			// ignore private-mode storage errors
		}
	},
	subscribe: (onVerified) => {
		if (typeof window === "undefined") return () => {};
		const handler = (event: StorageEvent) => {
			if (event.key === EMAIL_VERIFIED_KEY) onVerified();
		};
		window.addEventListener("storage", handler);
		return () => window.removeEventListener("storage", handler);
	}
};

export const announceEmailVerified = (email: string): void =>
	defaultVerificationChannel.announce(email);

export interface Visibility {
	isHidden: () => boolean;
	subscribe: (onVisible: () => void, onFocus: () => void) => () => void;
}

const defaultVisibility: Visibility = {
	isHidden: () => typeof document !== "undefined" && document.hidden,
	subscribe: (onVisible, onFocus) => {
		if (typeof document === "undefined" && typeof window === "undefined") return () => {};
		const handleVisibility = () => {
			if (typeof document !== "undefined" && !document.hidden) onVisible();
		};
		const handleFocus = () => {
			if (typeof document === "undefined" || !document.hidden) onFocus();
		};
		if (typeof document !== "undefined") {
			document.addEventListener("visibilitychange", handleVisibility);
		}
		if (typeof window !== "undefined") {
			window.addEventListener("focus", handleFocus);
		}
		return () => {
			if (typeof document !== "undefined") {
				document.removeEventListener("visibilitychange", handleVisibility);
			}
			if (typeof window !== "undefined") {
				window.removeEventListener("focus", handleFocus);
			}
		};
	}
};

export const hasUnverifiedEmails = (emails: ListEmailItem[]): boolean =>
	emails.some((email) => !email.verified);

interface RecheckEmailOptions {
	visibility?: Visibility;
	channel?: EmailVerificationChannel;
}

export const recheckUnverifiedEmails = (
	getInitial: () => ListEmailItem[],
	fetchLatest: () => Promise<ListEmailItem[]>,
	onUpdate: (emails: ListEmailItem[]) => void,
	options: RecheckEmailOptions = {}
): (() => void) => {
	const initial = getInitial();
	if (!hasUnverifiedEmails(initial)) return () => {};

	const visibility = options.visibility ?? defaultVisibility;
	const channel = options.channel ?? defaultVerificationChannel;

	let stopped = false;
	let inFlight = false;
	let coalesced = false;

	const runFetch = async (): Promise<void> => {
		if (stopped || inFlight) {
			if (inFlight) coalesced = true;
			return;
		}
		if (visibility.isHidden()) return;
		inFlight = true;
		try {
			const updated = await fetchLatest();
			if (!stopped) onUpdate(updated);
		} catch {
		} finally {
			inFlight = false;
			if (coalesced) {
				coalesced = false;
				void runFetch();
			}
		}
	};

	const trigger = () => {
		void runFetch();
	};

	const unsubscribeVisibility = visibility.subscribe(trigger, trigger);
	const unsubscribeChannel = channel.subscribe(trigger);

	return () => {
		stopped = true;
		unsubscribeVisibility();
		unsubscribeChannel();
	};
};
