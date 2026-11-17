import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sendViewerCookie } from "#lib/api/client.ts";
import type { DiffWorkerRequest } from "#lib/components/repo/diffWorker.ts";
import { streamPatchInWorker } from "#lib/components/repo/diffRpc.ts";

const posted = vi.hoisted(() => [] as unknown[]);
vi.mock("#lib/components/repo/diffWorker.ts?worker", () => ({
	default: class {
		onmessage: ((event: { data: unknown }) => void) | null = null;
		postMessage(request: { id: number }) {
			posted.push(request);
			queueMicrotask(() => this.onmessage?.({ data: { id: request.id, done: true } }));
		}
		terminate() {}
	}
}));

const bobbin = "https://bobbin.test";
const patch = `${bobbin}/xrpc/org.tangled.temp.git.formatPatch?repo=did:plc:secret&from=a&to=b`;

beforeEach(() => {
	posted.length = 0;
});

afterEach(() => {
	sendViewerCookie(null);
	vi.unstubAllGlobals();
});

describe("a patch streamed for the commit page", () => {
	const fetched = async () => {
		const fetch = vi.fn(async () => new Response("diff --git a/x b/x\n"));
		vi.stubGlobal("fetch", fetch);
		await streamPatchInWorker(patch, () => {});
		return (fetch.mock.calls[0] as unknown[])[1] as RequestInit;
	};

	it("sends bobbin's viewer cookie while the switch is on", async () => {
		sendViewerCookie(bobbin);
		expect((await fetched()).credentials).toBe("include");
	});

	it("sends no cookie while it's off", async () => {
		expect((await fetched()).credentials).toBeUndefined();
	});

	it("hands the worker the same choice when it has to fetch the patch itself", async () => {
		sendViewerCookie(bobbin);
		vi.stubGlobal(
			"fetch",
			vi.fn(async () => Promise.reject(new TypeError("stream not transferable")))
		);
		await streamPatchInWorker(patch, () => {});
		expect(posted).toEqual([expect.objectContaining({ url: patch, credentials: "include" })]);
	});
});

describe("the diff worker", () => {
	it("fetches a patch with the credentials it was handed", async () => {
		const worker = { postMessage: vi.fn(), onmessage: null as ((e: unknown) => void) | null };
		vi.stubGlobal("self", worker);
		const fetch = vi.fn(async () => new Response("diff --git a/x b/x\n"));
		vi.stubGlobal("fetch", fetch);
		vi.resetModules();
		await import("#lib/components/repo/diffWorker.ts");
		const request: DiffWorkerRequest = {
			id: 1,
			kind: "stream",
			url: patch,
			credentials: "include"
		};
		worker.onmessage?.({ data: request });
		await vi.waitFor(() => expect(worker.postMessage).toHaveBeenCalled());
		expect((fetch.mock.calls[0] as unknown[])[1]).toEqual({ credentials: "include" });
	});
});
