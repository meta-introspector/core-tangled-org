import { describe, expect, it } from "vitest";
import { whenShown } from "#lib/visibility.ts";

const fakePage = (state: { hidden: boolean; prerendering?: boolean }) => {
	const page = Object.assign(new EventTarget(), state);
	const change = (next: Partial<typeof state>, event: string) => {
		Object.assign(page, next);
		page.dispatchEvent(new Event(event));
	};
	return { page, change };
};

const track = (promise: Promise<void>) => {
	const seen = { done: false };
	void promise.then(() => (seen.done = true));
	return seen;
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("whenShown", () => {
	it("resolves at once on a visible page", async () => {
		const { page } = fakePage({ hidden: false, prerendering: false });
		const seen = track(whenShown(page));
		await flush();
		expect(seen.done).toBe(true);
	});

	it("waits for a background tab to come to the front", async () => {
		const { page, change } = fakePage({ hidden: true });
		const seen = track(whenShown(page));
		await flush();
		expect(seen.done).toBe(false);

		change({ hidden: false }, "visibilitychange");
		await flush();
		expect(seen.done).toBe(true);
	});

	it("waits for a prerender to be activated", async () => {
		const { page, change } = fakePage({ hidden: false, prerendering: true });
		const seen = track(whenShown(page));
		change({}, "visibilitychange");
		await flush();
		expect(seen.done).toBe(false);

		change({ prerendering: false }, "prerenderingchange");
		await flush();
		expect(seen.done).toBe(true);
	});

	it("keeps waiting when a prerender activates into a hidden tab", async () => {
		const { page, change } = fakePage({ hidden: true, prerendering: true });
		const seen = track(whenShown(page));
		change({ prerendering: false }, "prerenderingchange");
		await flush();
		expect(seen.done).toBe(false);

		change({ hidden: false }, "visibilitychange");
		await flush();
		expect(seen.done).toBe(true);
	});
});
