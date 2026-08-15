import { error, type NumericRange } from "@sveltejs/kit";
import { ClientResponseError } from "./client";

export const httpStatusFor = (cause: unknown): number => {
	if (cause instanceof ClientResponseError) {
		if (cause.status >= 400 && cause.status <= 599) return cause.status;
		switch (cause.error) {
			case "RecordNotFound":
				return 404;
			case "InvalidRequest":
				return 400;
			case "UpstreamFailed":
			case "UpstreamGone":
			case "InvalidRecord":
				return 502;
			case "Overloaded":
				return 503;
			default:
				return 500;
		}
	}
	return 500;
};

export const toHttpError = (cause: unknown, fallbackMessage = "Request failed"): never => {
	// SAFETY: httpStatusFor only ever returns 4xx or 5xx codes, which is the range
	// sveltekit's error() accepts. it returns a plain number.
	const status = httpStatusFor(cause) as NumericRange<400, 599>;
	const message =
		cause instanceof ClientResponseError ? (cause.description ?? cause.error) : fallbackMessage;
	throw error(status, message);
};

export const parallel = async <T extends Record<string, Promise<unknown>>>(
	tasks: T
): Promise<{ [K in keyof T]: Awaited<T[K]> }> => {
	// SAFETY: Object.keys widens to string[], but tasks is the only source of these keys.
	const keys = Object.keys(tasks) as (keyof T)[];
	const values = await Promise.all(keys.map((key) => tasks[key]));
	// SAFETY: starts empty and the loop below fills every key of T before it is returned.
	const out = {} as { [K in keyof T]: Awaited<T[K]> };
	keys.forEach((key, index) => {
		// SAFETY: Promise.all keeps the input order, so values[index] awaits tasks[key].
		out[key] = values[index] as Awaited<T[keyof T]>;
	});
	return out;
};

// this cache keeps one promise for each request key, so concurrent calls share it.
export interface RequestCache {
	run<T>(key: string, load: () => Promise<T>): Promise<T>;
}

export const createRequestCache = (): RequestCache => {
	const entries = new Map<string, Promise<unknown>>();
	return {
		run<T>(key: string, load: () => Promise<T>): Promise<T> {
			// SAFETY: the cache is keyed by request, and every caller of a given key passes
			// the same loader, so an entry always resolves to that loader's T.
			const existing = entries.get(key) as Promise<T> | undefined;
			if (existing) return existing;
			const pending = load();
			entries.set(key, pending);
			return pending;
		}
	};
};
