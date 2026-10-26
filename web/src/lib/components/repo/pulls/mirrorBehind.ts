import { ClientResponseError } from "#lib/api/client.ts";

// knotmirror answers this for a fork pull's head until it has resynced the upstream
export const isMirrorBehind = (cause: unknown): boolean =>
	cause instanceof ClientResponseError && cause.error === "RevisionNotFound";

// about 30s in all, then the page asks the viewer to refresh
export const MIRROR_BEHIND_DELAYS = [
	1_000, 1_000, 2_000, 2_000, 2_000, 2_000, 2_000, 2_000, 4_000, 4_000, 4_000, 4_000
];

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export const retryWhileMirrorBehind = async <T>(
	operation: () => Promise<T>,
	{
		onBehind,
		stopped = () => false,
		sleep = wait
	}: {
		onBehind?: () => void;
		stopped?: () => boolean;
		sleep?: (ms: number) => Promise<unknown>;
	} = {}
): Promise<T> => {
	for (let attempt = 0; ; attempt++) {
		try {
			return await operation();
		} catch (cause) {
			if (!isMirrorBehind(cause) || attempt >= MIRROR_BEHIND_DELAYS.length || stopped())
				throw cause;
			onBehind?.();
			await sleep(MIRROR_BEHIND_DELAYS[attempt]);
			if (stopped()) throw cause;
		}
	}
};

export type MirrorWait = "waiting" | "stalled";

// `behind` is whether the current check has already seen the mirror without the head
export const mirrorWait = (
	check: { loading: boolean; cause: unknown },
	behind: boolean
): MirrorWait | undefined => {
	if (check.loading) return behind ? "waiting" : undefined;
	return isMirrorBehind(check.cause) ? "stalled" : undefined;
};

export const explainMirrorBehind = (cause: unknown): unknown =>
	isMirrorBehind(cause)
		? new Error("The mirror hasn't caught up with this pull yet, try again in a moment.", {
				cause
			})
		: cause;
