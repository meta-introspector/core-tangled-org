import { beforeEach, describe, expect, it, vi } from "vitest";
import { ClientResponseError } from "@atcute/client";
import type { BobbinContext } from "#lib/api/client.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import { atUriOf } from "#lib/api/syntax.ts";
import { getTickets } from "#lib/api/records.ts";
import { resolveMarkdownMentions, type MarkdownMention } from "#lib/api/markupMentions.ts";

vi.mock("#lib/api/identity.ts", () => ({ resolveMiniDoc: vi.fn() }));
vi.mock("#lib/api/records.ts", () => ({ getTickets: vi.fn() }));

const ctx = {} as BobbinContext;
const repo = "did:plc:repo";
const uri = (rkey: string) => atUriOf(`at://${repo}/org.tangled.track.ticket/${rkey}`);
const bound: MarkdownMention = {
	$type: "org.tangled.markup.markdown#mentionUser",
	handle: "ada.test",
	did: "did:plc:original"
};

beforeEach(() => vi.resetAllMocks());

describe("resolveMarkdownMentions", () => {
	it("resolves typed labels once and preserves the text's handle spelling", async () => {
		vi.mocked(resolveMiniDoc).mockResolvedValue({ did: "did:plc:ada" } as never);
		vi.mocked(getTickets).mockResolvedValue({
			items: [
				{
					uri: uri("12"),
					cid: "bafyticket",
					value: { targetBranch: undefined } as never
				}
			]
		});
		const mentions = await resolveMarkdownMentions(
			ctx,
			repo,
			"@Ada.test @Ada.test #12 #12 #issue/12 #pull/12"
		);
		expect(resolveMiniDoc).toHaveBeenCalledExactlyOnceWith(ctx, "ada.test");
		expect(getTickets).toHaveBeenCalledExactlyOnceWith(ctx, [uri("12")]);
		expect(mentions).toEqual([
			{ ...bound, handle: "Ada.test", did: "did:plc:ada" },
			{
				$type: "org.tangled.markup.markdown#mentionRecord",
				label: "12",
				record: { uri: uri("12"), cid: "bafyticket" }
			},
			{
				$type: "org.tangled.markup.markdown#mentionRecord",
				label: "issue/12",
				record: { uri: uri("12"), cid: "bafyticket" }
			}
		]);
	});

	it("keeps original bindings on edits and drops removed or code-only labels", async () => {
		const record: MarkdownMention = {
			$type: "org.tangled.markup.markdown#mentionRecord",
			label: "12",
			record: { uri: uri("12"), cid: "bafyoriginal" }
		};
		const mentions = await resolveMarkdownMentions(ctx, repo, "@ada.test #12 `@gone.test`", [
			bound,
			record,
			{ ...bound, handle: "gone.test" }
		]);
		expect(mentions).toEqual([bound, record]);
		expect(resolveMiniDoc).not.toHaveBeenCalled();
		expect(getTickets).not.toHaveBeenCalled();
	});

	it("leaves unknown handles and missing tickets unresolved", async () => {
		vi.mocked(resolveMiniDoc).mockRejectedValue(
			new ClientResponseError({ status: 404, data: { error: "RecordNotFound" } })
		);
		vi.mocked(getTickets).mockResolvedValue({ items: [] });
		expect(
			await resolveMarkdownMentions(ctx, repo, "@missing.test #404 #unsupported/path")
		).toEqual([]);
	});

	it("does not silently save without mentions when resolution fails", async () => {
		vi.mocked(resolveMiniDoc).mockRejectedValue(new Error("offline"));
		await expect(resolveMarkdownMentions(ctx, repo, "@ada.test")).rejects.toThrow("offline");
	});

	it("resolves user mentions without a repo and never treats the author as a repo", async () => {
		vi.mocked(resolveMiniDoc).mockResolvedValue({ did: "did:plc:ada" } as never);
		expect(await resolveMarkdownMentions(ctx, undefined, "@ada.test #12")).toEqual([
			{ ...bound, did: "did:plc:ada" }
		]);
		expect(getTickets).not.toHaveBeenCalled();
	});
});
