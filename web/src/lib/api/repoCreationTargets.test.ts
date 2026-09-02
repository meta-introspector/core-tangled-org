import { describe, expect, it, vi } from "vitest";
import type { Did } from "@atcute/lexicons/syntax";
import type { BobbinContext } from "./client";
import { availableKnots, availableSpindles } from "./repoCreationTargets";

const did = "did:plc:alice" as Did;

describe("availableSpindles", () => {
	it("merges owned spindles and memberships across pages", async () => {
		const responses = [
			{
				items: [
					{
						uri: "at://did:plc:alice/sh.tangled.spindle/owned.example",
						value: {}
					}
				],
				cursor: "next"
			},
			{
				items: [
					{
						uri: "at://did:plc:owner/sh.tangled.spindle.member/one",
						value: { instance: "member.example" }
					},
					{
						uri: "at://did:plc:owner/sh.tangled.spindle.member/two",
						value: { instance: "owned.example" }
					},
					{ uri: "at://did:plc:owner/sh.tangled.spindle.member/bad", value: {} }
				]
			},
			{
				items: [
					{
						uri: "at://did:plc:alice/sh.tangled.spindle/another.example",
						value: {}
					}
				]
			}
		];
		const call = vi.fn(async (_schema: unknown, _options: unknown) => ({
			ok: true,
			data: responses.shift()
		}));
		const ctx = { xrpc: { call } } as unknown as BobbinContext;

		await expect(availableSpindles(ctx, did)).resolves.toEqual([
			"another.example",
			"member.example",
			"owned.example"
		]);
		expect(call).toHaveBeenCalledTimes(3);
		expect(call.mock.calls[0][1]).toMatchObject({ params: { subject: did, limit: 1_000 } });
		expect(call.mock.calls[2][1]).toMatchObject({ params: { cursor: "next" } });
	});
});

describe("availableKnots", () => {
	it("merges owned knots and memberships", async () => {
		const call = vi.fn(async (_schema: unknown, _options: unknown) => ({
			ok: true,
			data: {
				items: [
					{
						uri: "at://did:plc:alice/sh.tangled.knot/owned.example",
						value: {}
					}
				]
			}
		}));
		const fetch = vi.fn(
			async () =>
				new Response(
					JSON.stringify({
						items: [
							{
								uri: "at://did:plc:owner/sh.tangled.knot.member/one",
								value: { domain: "member.example" }
							},
							{
								uri: "at://did:plc:owner/sh.tangled.knot.member/two",
								value: { domain: "owned.example" }
							}
						]
					}),
					{ status: 200, headers: { "content-type": "application/json" } }
				)
		);
		const ctx = {
			xrpc: { call },
			serviceUrl: "https://bobbin.example",
			fetch
		} as unknown as BobbinContext;

		await expect(availableKnots(ctx, did)).resolves.toEqual([
			"member.example",
			"owned.example"
		]);
		expect(call).toHaveBeenCalledTimes(1);
		expect(fetch).toHaveBeenCalledTimes(1);
		const [url] = fetch.mock.calls[0];
		expect(String(url)).toBe(
			"https://bobbin.example/xrpc/sh.tangled.knot.listMembers?subject=did%3Aplc%3Aalice&limit=1000"
		);
	});
});
