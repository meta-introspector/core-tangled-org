import { afterEach, expect, it, vi } from "vitest";
import { createPreviewStore } from "#lib/server/featurePreviews.ts";

const alice = "did:plc:alice";
const bob = "did:plc:bob";
const list = JSON.stringify({ "private-repos": [alice, alice], other: [alice, bob] });

const reply = (text: string, etag?: string) => ({ text, etag });

it("does nothing without a source", () => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	expect(store.refresh(undefined, 0)).toBeUndefined();
	expect(store.forDid(alice)).toEqual([]);
	expect(warn).not.toHaveBeenCalled();
});

it("reads a single snapshot in the background and only returns flags for the requested DID", async () => {
	const store = createPreviewStore();
	const read = vi.fn(async () => reply(list));
	const pending = store.refresh(read, 0);
	expect(store.forDid(alice)).toEqual([]);
	expect(store.refresh(read, 3_000)).toBeUndefined();
	await pending;
	expect(read).toHaveBeenCalledTimes(1);
	expect(store.forDid(alice)).toEqual(["private-repos", "other"]);
	expect(store.forDid(bob)).toEqual(["other"]);
	expect(store.forDid("alice.test")).toEqual([]);
});

it("refreshes no more than once every three seconds and can clear the list", async () => {
	const store = createPreviewStore();
	const read = vi
		.fn(async () => reply(list))
		.mockResolvedValueOnce(reply(list))
		.mockResolvedValueOnce(reply("{}"));
	await store.refresh(read, 0);
	expect(store.refresh(read, 2_999)).toBeUndefined();
	expect(store.forDid(alice)).toContain("private-repos");
	await store.refresh(read, 3_000);
	expect(read).toHaveBeenCalledTimes(2);
	expect(store.forDid(alice)).toEqual([]);
});

it("polls on a timer even a millisecond early, but never twice at once", async () => {
	const store = createPreviewStore();
	const read = vi.fn(async () => reply(list));
	await store.refresh(read, 0);
	await store.poll(read);
	expect(read).toHaveBeenCalledTimes(2);
	const pending = store.poll(read);
	expect(store.poll(read)).toBeUndefined();
	await pending;
	expect(read).toHaveBeenCalledTimes(3);
});

it("sends the last etag and keeps the snapshot on not modified", async () => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	const read = vi
		.fn<(etag: string | undefined) => Promise<ReturnType<typeof reply> | "unchanged">>()
		.mockResolvedValueOnce(reply(list, '"v1"'))
		.mockResolvedValueOnce("unchanged")
		.mockResolvedValueOnce(reply('{"new":["*"]}', '"v2"'))
		.mockResolvedValueOnce("unchanged");
	for (let i = 0; i < 4; i++) await store.poll(read);
	expect(read.mock.calls.map(([etag]) => etag)).toEqual([undefined, '"v1"', '"v1"', '"v2"']);
	expect(store.forDid(alice)).toEqual(["new"]);
	expect(warn).not.toHaveBeenCalled();
});

it("keeps the last good list on failures and warns once", async () => {
	const warn = vi.fn();
	const store = createPreviewStore(warn);
	const read = vi.fn(async (): Promise<ReturnType<typeof reply>> => reply(list));
	await store.refresh(read, 0);
	read.mockRejectedValueOnce(new Error("unreachable")).mockRejectedValueOnce(new Error("again"));
	await store.refresh(read, 3_000);
	await store.refresh(read, 6_000);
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
	await store.refresh(async () => reply(text), 0);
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
	get FEATURE_PREVIEWS_URL() {
		return runtime.FEATURE_PREVIEWS_URL;
	},
	get FEATURE_PREVIEWS_TOKEN() {
		return runtime.FEATURE_PREVIEWS_TOKEN;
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
const load = () => import("#lib/server/featurePreviews.ts");

it("only uses the flags for the current live viewer", async () => {
	runtime.FEATURE_PREVIEWS = list;
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toContain("private-repos");
	expect(viewerPreviews(session(), bob)).toEqual([]);
	expect(viewerPreviews(null, alice)).toEqual([]);
	expect(viewerPreviews({ ...session(), expiresAt: 0 }, alice)).toEqual([]);
});

it("loads the Worker binding in waitUntil instead of falling back to env", async () => {
	runtime.FEATURE_PREVIEWS = list;
	worker.FEATURE_PREVIEWS = { get: vi.fn(async () => '{"new":["*"]}') };
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toEqual([]);
	expect(viewerPreviews(session(), alice)).toEqual([]);
	expect(waitUntil).toHaveBeenCalledOnce();
	await waitUntil.mock.calls[0][0];
	expect(worker.FEATURE_PREVIEWS.get).toHaveBeenCalledWith("previews");
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
});

const configured = () =>
	Object.assign(runtime, {
		FEATURE_PREVIEWS: list,
		FEATURE_PREVIEWS_URL: "https://previews.example.workers.dev/",
		FEATURE_PREVIEWS_TOKEN: "read-only"
	});

const answer = (etag: string, body: string) => (init?: RequestInit) =>
	new Headers(init?.headers).get("if-none-match") === etag
		? new Response(null, { status: 304, headers: { etag } })
		: new Response(body, { headers: { etag } });

it("polls the preview worker every three seconds and does not read env when configured", async () => {
	vi.useFakeTimers();
	configured();
	const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response('{"new":["*"]}'));
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	expect(viewerPreviews(session(), alice)).toEqual([]);
	await vi.advanceTimersByTimeAsync(0);
	expect(fetch).toHaveBeenCalledExactlyOnceWith(
		"https://previews.example.workers.dev/previews",
		expect.objectContaining({
			headers: { authorization: "Bearer read-only" },
			signal: expect.any(AbortSignal)
		})
	);
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
	for (let tick = 1; tick <= 10; tick++) {
		await vi.advanceTimersByTimeAsync(3_000);
		expect(fetch).toHaveBeenCalledTimes(1 + tick);
	}
});

it("revalidates with the etag and keeps the list on not modified", async () => {
	vi.useFakeTimers();
	configured();
	const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
	const fetch = vi.fn(async (_url: string, init?: RequestInit) =>
		answer('"v1"', '{"new":["*"]}')(init)
	);
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	await vi.advanceTimersByTimeAsync(3_000);
	await vi.advanceTimersByTimeAsync(3_000);
	expect(fetch).toHaveBeenCalledTimes(3);
	expect(new Headers(fetch.mock.calls[0][1]?.headers).has("if-none-match")).toBe(false);
	expect(new Headers(fetch.mock.calls[1][1]?.headers).get("if-none-match")).toBe('"v1"');
	expect(new Headers(fetch.mock.calls[2][1]?.headers).get("if-none-match")).toBe('"v1"');
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
	expect(warn).not.toHaveBeenCalled();
});

it("keeps the last good list while the worker fails", async () => {
	vi.useFakeTimers();
	configured();
	const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
	let status = 200;
	const fetch = vi.fn(async (_url: string, _init?: RequestInit) =>
		status === 200
			? new Response('{"new":["*"]}', { headers: { etag: '"v1"' } })
			: new Response("no", { status })
	);
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	await vi.advanceTimersByTimeAsync(0);
	status = 503;
	await vi.advanceTimersByTimeAsync(60 * 60_000);
	expect(viewerPreviews(session(), alice)).toEqual(["new"]);
	expect(warn).toHaveBeenCalledTimes(1);
});

it("has no previews until the worker sends a good list", async () => {
	vi.useFakeTimers();
	configured();
	vi.spyOn(console, "warn").mockImplementation(() => {});
	const fetch = vi.fn(
		async (_url: string, _init?: RequestInit): Promise<Response> => new Response("<html>")
	);
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	await vi.advanceTimersByTimeAsync(10_000);
	expect(viewerPreviews(session(), alice)).toEqual([]);
	fetch.mockRejectedValue(new Error("offline"));
	await vi.advanceTimersByTimeAsync(10_000);
	expect(viewerPreviews(session(), alice)).toEqual([]);
});

it("does not poll or fall back to env with only half of the worker config", async () => {
	vi.useFakeTimers();
	vi.spyOn(console, "warn").mockImplementation(() => {});
	Object.assign(runtime, {
		FEATURE_PREVIEWS: list,
		FEATURE_PREVIEWS_URL: "https://previews.example.workers.dev"
	});
	const fetch = vi.fn(async () => new Response(list));
	vi.stubGlobal("fetch", fetch);
	const { startFeaturePreviews, viewerPreviews } = await load();
	startFeaturePreviews();
	await vi.advanceTimersByTimeAsync(10_000);
	expect(fetch).not.toHaveBeenCalled();
	expect(viewerPreviews(session(), alice)).toEqual([]);
});
