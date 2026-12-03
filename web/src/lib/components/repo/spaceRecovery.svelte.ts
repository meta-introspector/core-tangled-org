import { refreshAll } from "$app/navigation";
import { page } from "$app/state";
import { getContext, setContext, tick } from "svelte";
import { isSpaceUpdating } from "#lib/api/load.ts";
import { retryRepoLoad } from "#lib/components/repo/retryLoad.ts";

const SPACE_RECOVERY = Symbol();
const routeKey = () => page.url.pathname + page.url.search;
const statusOf = (cause: unknown): unknown =>
	typeof cause === "object" && cause !== null && "status" in cause ? cause.status : undefined;

export const provideSpaceRecovery = () => {
	let key = $state<string>();
	let stop: (() => void) | undefined;
	let resetBoundary: (() => void) | undefined;
	const clear = () => {
		stop?.();
		stop = undefined;
		resetBoundary = undefined;
		key = undefined;
	};
	const recovery = {
		get waiting() {
			return key === routeKey();
		},
		watch(reset?: () => void) {
			if (!recovery.waiting) {
				clear();
				key = routeKey();
				stop = retryRepoLoad(
					async (signal) => {
						await refreshAll();
						if (signal.aborted || !recovery.waiting) return;
						if (isSpaceUpdating(page.error) || page.status === 404) return;
						const results = await Promise.allSettled(Object.values(page.data));
						if (
							results.some(
								(result) =>
									result.status === "rejected" &&
									(isSpaceUpdating(result.reason) ||
										statusOf(result.reason) === 404)
							)
						)
							return;
						if (signal.aborted || !recovery.waiting) return;
						resetBoundary?.();
						await tick();
						clear();
					},
					{ onExpired: clear }
				);
			}
			if (reset) resetBoundary = reset;
			return () => {
				if (resetBoundary === reset) resetBoundary = undefined;
			};
		}
	};
	setContext(SPACE_RECOVERY, recovery);
	$effect(() => {
		const route = routeKey();
		if (key !== undefined && key !== route) clear();
	});
	$effect(() => clear);
	return recovery;
};

export const getSpaceRecovery = () =>
	getContext<ReturnType<typeof provideSpaceRecovery> | undefined>(SPACE_RECOVERY);
