import { afterEach, expect, it, vi } from "vitest";
import { createPreviewStore } from "#lib/server/featurePreviews.ts";

const alice = "did:plc:alice";
const bob = "did:plc:bob";
const list = JSON.stringify({ "private-repos": [alice, alice], other: [alice, bob] });

it("does nothing without a source", () => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	expect(store.refresh(undefined, 0)).toBeUndefined();
	expect(store.forDid(alice)).toEqual([]);
	expect(warn).not.toHaveBeenCalled();
});

it("reads a single snapshot in the background and only returns flags for the requested DID", async () => {
	const store = createPreviewStore();
	const read = vi.fn(async () => list);
	const pending = store.refresh(read, 0);
	expect(store.forDid(alice)).toEqual([]);
	expect(store.refresh(read, 30_000)).toBeUndefined();
	await pending;
	expect(read).toHaveBeenCalledTimes(1);
	expect(store.forDid(alice)).toEqual(["private-repos", "other"]);
	expect(store.forDid(bob)).toEqual(["other"]);
	expect(store.forDid("alice.test")).toEqual([]);
});

it("refreshes no more than once every thirty seconds and can clear the list", async () => {
	const store = createPreviewStore();
	const read = vi
		.fn(async () => list)
		.mockResolvedValueOnce(list)
		.mockResolvedValueOnce("{}");
	await store.refresh(read, 0);
	expect(store.refresh(read, 29_999)).toBeUndefined();
	expect(store.forDid(alice)).toContain("private-repos");
	await store.refresh(read, 30_000);
	expect(read).toHaveBeenCalledTimes(2);
	expect(store.forDid(alice)).toEqual([]);
});

it("keeps the last good list on failures and warns once", async () => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	const read = vi.fn(async (): Promise<string | null> => list);
	await store.refresh(read, 0);
	read.mockRejectedValueOnce(new Error("unreachable")).mockResolvedValueOnce(null);
	await store.refresh(read, 30_000);
	await store.refresh(read, 60_000);
	expect(store.forDid(alice)).toContain("private-repos");
	expect(warn).toHaveBeenCalledTimes(1);
});

it.each([
	"null",
	"[]",
	"{",
	'{"private-repos":"did:plc:alice"}',
	'{"private-repos":["alice.test"]}'
])("rejects a malformed snapshot: %s", async (text) => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	await store.refresh(async () => text, 0);
	expect(store.forDid(alice)).toEqual([]);
	expect(warn).toHaveBeenCalledOnce();
});

it("supports everyone without granting previews to signed-out viewers", () => {
	const store = createPreviewStore();
	store.set(JSON.stringify({ "private-repos": ["*", alice], other: [alice] }));
	expect(store.forDid(alice)).toEqual(["other", "private-repos"]);
	expect(store.forDid(bob)).toEqual(["private-repos"]);
	expect(store.forDid(undefined)).toEqual([]);
});

const { runtime, worker, waitUntil } = vi.hoisted(() => ({
	runtime: {} as Record<string, string>,
	worker: {} as { FEATURE_PREVIEWS?: { get(key: string): Promise<string | null> } },
	waitUntil: vi.fn<(work: Promise<void>) => void>()
}));
vi.mock("$app/env/private", () => ({
	get FEATURE_PREVIEWS() {
		return runtime.FEATURE_PREVIEWS;
	},
	get FEATURE_PREVIEWS_KV_ACCOUNT_ID() {
		return runtime.FEATURE_PREVIEWS_KV_ACCOUNT_ID;
	},
	get FEATURE_PREVIEWS_KV_NAMESPACE_ID() {
		return runtime.FEATURE_PREVIEWS_KV_NAMESPACE_ID;
	},
	get FEATURE_PREVIEWS_KV_TOKEN() {
		return runtime.FEATURE_PREVIEWS_KV_TOKEN;
	}
}));
vi.mock("cloudflare:workers", () => ({
	env: worker,
	get waitUntil() {
		return worker.FEATURE_PREVIEWS ? waitUntil : undefined;
	}
}));

afterEach(() => {
	for (const name of Object.keys(runtime)) delete runtime[name];
	delete worker.FEATURE_PREVIEWS;
	waitUntil.mockClear();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
	vi.useRealTimers();
	vi.resetModules();
});

const session = () => ({ did: alice, issuedAt: 0, expiresAt: Date.now() + 60_000 });

it("only uses the flags for the current live viewer", async () => {
	runtime.FEATURE_PREVIEWS = list;
	const { startFeaturePreviews, viewerPreviews } = await import("#lib/server/featurePreviews.ts");
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toContain("private-repos");
	expect(viewerPreviews(session(), bob)).toEqual([]);
	expect(viewerPreviews(null, alice)).toEqual([]);
	expect(viewerPreviews({ ...session(), expiresAt: 0 }, alice)).toEqual([]);
});

it("loads the Worker binding in waitUntil instead of falling back to env", async () => {
	runtime.FEATURE_PREVIEWS = list;
	worker.FEATURE_PREVIEWS = { get: vi.fn(async () => '{"new":["*"]}') };
	const { startFeaturePreviews, viewerPreviews } = await import("#lib/server/featurePreviews.ts");
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toEqual([]);
	expect(viewerPreviews(session(), alice)).toEqual([]);
	expect(waitUntil).toHaveBeenCalledOnce();
	await waitUntil.mock.calls[0][0];
	expect(worker.FEATURE_PREVIEWS.get).toHaveBeenCalledWith("previews");
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
});

it("refreshes Bun KV over REST with a deadline and does not read env when configured", async () => {
	vi.useFakeTimers();
	Object.assign(runtime, {
		FEATURE_PREVIEWS: list,
		FEATURE_PREVIEWS_KV_ACCOUNT_ID: "account",
		FEATURE_PREVIEWS_KV_NAMESPACE_ID: "space",
		FEATURE_PREVIEWS_KV_TOKEN: "read-only"
	});
	const fetch = vi.fn(async () => new Response('{"new":["*"]}'));
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await import("#lib/server/featurePreviews.ts");
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toEqual([]);
	await vi.advanceTimersByTimeAsync(0);
	expect(fetch).toHaveBeenCalledExactlyOnceWith(
		"https://api.cloudflare.com/client/v4/accounts/account/storage/kv/namespaces/space/values/previews",
		expect.objectContaining({
			headers: { authorization: "Bearer read-only" },
			signal: expect.any(AbortSignal)
		})
	);
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
	await vi.advanceTimersByTimeAsync(30_000);
	expect(fetch).toHaveBeenCalledTimes(2);
});
