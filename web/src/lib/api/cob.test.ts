import { afterEach, describe, expect, it, vi } from "vitest";
import type { CanonicalResourceUri, Did, Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { ClientResponseError } from "@atcute/client";
import oauthMetadata from "$lib/oauth-client-metadata";
import { missingPermissions } from "$lib/auth/scopes";
import type * as Cob from "$lib/api/cob";

const agent = { sub: "did:plc:limpet" } as unknown as OAuthUserAgent;
const knot = new URL("https://knot.oyster.cafe");
const repo = "did:plc:barnacle" as Did;
const collection = "org.tangled.track.ticket" as Nsid;
const record = { $type: "org.tangled.track.ticket", title: { text: "kelp" } };
const uri = "at://did:plc:barnacle/org.tangled.track.ticket/3lk" as CanonicalResourceUri;
const written = { uri, cid: "bafyknot" };
const from = { uri, cid: "bafyread" };

const load = async (...responses: (() => Response)[]) => {
	vi.resetModules();
	const minted: { aud: string; lxm: string }[] = [];
	vi.doMock("$app/environment", () => ({ browser: true }));
	vi.doMock("$lib/auth/agent", () => ({
		mintServiceAuth: async (_agent: unknown, { aud, lxm }: { aud: string; lxm: string }) => {
			minted.push({ aud, lxm });
			return `token-for-${aud}`;
		}
	}));
	const cob = (await import("$lib/api/cob")) as typeof Cob;
	const cache = await import("$lib/api/cache");
	const calls: { url: string; init: RequestInit }[] = [];
	vi.stubGlobal("fetch", async (input: URL | RequestInfo, init?: RequestInit) => {
		calls.push({ url: String(input), init: init ?? {} });
		return (responses.shift() ?? (() => Response.json(written)))();
	});
	const sent = (index = 0) => JSON.parse(String(calls[index].init.body));
	return { cob, cache, minted, calls, sent };
};

afterEach(() => {
	vi.unstubAllGlobals();
});

describe("cob writes go to the repo's knot", () => {
	it("creates without an rkey and returns what the knot minted", async () => {
		const { cob, minted, calls, sent } = await load();

		const result = await cob.createCob(agent, knot, repo, collection, record);

		expect(result).toEqual(written);
		expect(calls[0].url).toBe(`${knot.origin}/xrpc/com.atproto.repo.createRecord`);
		expect(sent()).toEqual({ repo, collection, record });
		expect(minted).toEqual([{ aud: repo, lxm: "com.atproto.repo.createRecord" }]);
		expect(new Headers(calls[0].init.headers).get("authorization")).toBe(
			`Bearer token-for-${repo}`
		);
	});

	it("sends the rkey when the caller picks one", async () => {
		const { cob, sent } = await load();
		const label = { $type: "org.tangled.label.definition", name: "bug" };

		await cob.createCob(
			agent,
			knot,
			repo,
			"org.tangled.label.definition" as Nsid,
			label,
			"bug"
		);

		expect(sent()).toEqual({
			repo,
			collection: "org.tangled.label.definition",
			rkey: "bug",
			record: label
		});
	});

	it("edits the record the ref names, against its cid", async () => {
		const { cob, minted, sent } = await load();

		await cob.editCob(agent, knot, from, record);

		expect(sent()).toEqual({ repo, collection, rkey: "3lk", swapRecord: "bafyread", record });
		expect(minted[0]).toEqual({ aud: repo, lxm: "com.atproto.repo.putRecord" });
	});

	it("erases the record the ref names, against its cid", async () => {
		const { cob, minted, sent } = await load(() => Response.json({ commit: {} }));

		await cob.eraseCob(agent, knot, from);

		expect(sent()).toEqual({ repo, collection, rkey: "3lk", swapRecord: "bafyread" });
		expect(minted[0].lxm).toBe("com.atproto.repo.deleteRecord");
	});

	it("drops cached reads after a write lands", async () => {
		const { cob, cache } = await load();
		const read = vi.fn().mockResolvedValue("stale");

		await cache.cached("issues:did:plc:barnacle:open:", 30_000, read);
		await cob.createCob(agent, knot, repo, collection, record);
		await cache.cached("issues:did:plc:barnacle:open:", 30_000, read);

		expect(read).toHaveBeenCalledTimes(2);
	});

	it("surfaces the knot's refusal and keeps the cache", async () => {
		const { cob, cache } = await load(() =>
			Response.json({ error: "Forbidden", message: "policy leaves you out" }, { status: 403 })
		);
		const read = vi.fn().mockResolvedValue("fresh");

		await cache.cached("issues:did:plc:barnacle:open:", 30_000, read);
		const thrown = await cob.createCob(agent, knot, repo, collection, record).catch((e) => e);
		await cache.cached("issues:did:plc:barnacle:open:", 30_000, read);

		expect(thrown).toBeInstanceOf(ClientResponseError);
		expect((thrown as ClientResponseError).error).toBe("Forbidden");
		expect(read).toHaveBeenCalledTimes(1);
	});

	it("won't make a ref from a view that's missing its cid", async () => {
		const { cob } = await load();

		expect(() => cob.cobRefOf({ uri })).toThrow();
		expect(cob.cobRefOf({ uri, cid: "bafyread" })).toEqual(from);
	});
});

describe("updateCob edits the version the knot holds", () => {
	const stored = {
		uri,
		cid: "bafystored",
		value: { ...record, body: "old", "x-tngl-editor": "did:plc:limpet" }
	};

	it("reads from the knot, drops the editor field and swaps against the read cid", async () => {
		const { cob, calls, sent } = await load(
			() => Response.json(stored),
			() => Response.json(written)
		);

		const result = await cob.updateCob(
			agent,
			knot,
			uri,
			(current: typeof record & { body?: string }) => ({ ...current, body: "new" })
		);

		expect(calls[0].url).toBe(
			`${knot.origin}/xrpc/com.atproto.repo.getRecord?repo=did%3Aplc%3Abarnacle&collection=org.tangled.track.ticket&rkey=3lk`
		);
		expect(calls[0].init.headers).not.toHaveProperty("authorization");
		expect(sent(1)).toEqual({
			repo,
			collection,
			rkey: "3lk",
			swapRecord: "bafystored",
			record: { ...record, body: "new" }
		});
		expect(result).toEqual({ ...written, value: { ...record, body: "new" } });
	});
});

describe("the client metadata covers writes addressed to a repo did", () => {
	it.each(["createRecord", "putRecord", "deleteRecord"])("grants %s", (method) => {
		const wanted = [
			{ resource: "rpc", lxm: `com.atproto.repo.${method}` as Nsid, aud: repo }
		] as const;

		expect(missingPermissions(oauthMetadata.scope, wanted)).toEqual([]);
	});
});
