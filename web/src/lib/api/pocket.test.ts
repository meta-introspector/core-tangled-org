import { describe, expect, it, vi } from "vitest";
import { createBobbinClient } from "#lib/api/client.ts";
import { deletePocketRecord, putPocketRecord, readPocketRecord } from "#lib/api/pocket.ts";
import { nsidOf, recordKeyOf } from "#lib/api/syntax.ts";
import type { Fetch } from "#lib/fetch.ts";

const DECLARATION = nsidOf("org.tangled.repo.declaration");

const answering = (status: number, body: unknown) => {
	const fetch = vi.fn<Fetch>(
		async () =>
			new Response(body === undefined ? null : JSON.stringify(body), {
				status,
				headers: { "content-type": "application/json" }
			})
	);
	return {
		ctx: createBobbinClient({ serviceUrl: "https://bobbin.example.com", fetch }),
		fetch
	};
};

describe("readPocketRecord", () => {
	it("asks for the collection and rkey and hands back the value", async () => {
		const { ctx, fetch } = answering(200, { value: { repo: "did:plc:repo" } });

		await expect(readPocketRecord(ctx, DECLARATION, recordKeyOf("demo"))).resolves.toEqual({
			repo: "did:plc:repo"
		});

		const url = new URL(String(fetch.mock.calls[0][0]));
		expect(url.pathname).toBe("/xrpc/com.bad-example.pocket.getRecord");
		expect(Object.fromEntries(url.searchParams)).toEqual({
			collection: "org.tangled.repo.declaration",
			rkey: "demo"
		});
	});

	it.each(["RecordNotFound", "NotFound"])(
		"an answer of %s is a missing record",
		async (error) => {
			const { ctx } = answering(400, { error });

			await expect(
				readPocketRecord(ctx, DECLARATION, recordKeyOf("demo"))
			).resolves.toBeNull();
		}
	);

	it("a failed read throws instead of looking like a free name", async () => {
		const { ctx } = answering(500, { error: "InternalServerError" });

		await expect(readPocketRecord(ctx, DECLARATION, recordKeyOf("demo"))).rejects.toThrow();
	});
});

describe("putPocketRecord", () => {
	it("sends the record under its collection and rkey", async () => {
		const { ctx, fetch } = answering(200, undefined);
		const record = { $type: "org.tangled.repo.declaration", repo: "did:plc:repo" };

		await putPocketRecord(ctx, DECLARATION, recordKeyOf("demo"), record);

		const [input, init] = fetch.mock.calls[0];
		expect(new URL(String(input)).pathname).toBe("/xrpc/com.bad-example.pocket.putRecord");
		expect(JSON.parse(String(init?.body))).toEqual({
			collection: "org.tangled.repo.declaration",
			rkey: "demo",
			record
		});
	});

	it("a refusal throws", async () => {
		const { ctx } = answering(400, { error: "InvalidRequest" });

		await expect(
			putPocketRecord(ctx, DECLARATION, recordKeyOf("demo"), { $type: "x" })
		).rejects.toThrow();
	});
});

describe("deletePocketRecord", () => {
	it("names the collection and rkey", async () => {
		const { ctx, fetch } = answering(200, undefined);

		await deletePocketRecord(ctx, DECLARATION, recordKeyOf("demo"));

		const [input, init] = fetch.mock.calls[0];
		expect(new URL(String(input)).pathname).toBe("/xrpc/com.bad-example.pocket.deleteRecord");
		expect(JSON.parse(String(init?.body))).toEqual({
			collection: "org.tangled.repo.declaration",
			rkey: "demo"
		});
	});

	it("a record that is already gone is fine", async () => {
		const { ctx } = answering(400, { error: "RecordNotFound" });

		await expect(
			deletePocketRecord(ctx, DECLARATION, recordKeyOf("demo"))
		).resolves.toBeUndefined();
	});
});
