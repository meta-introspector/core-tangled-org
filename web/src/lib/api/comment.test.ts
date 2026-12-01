import { describe, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { atUriOf, cidOf, knotOf, recordKeyOf } from "#lib/api/syntax.ts";
import { createComment, editComment, putComment, type CommentRecord } from "#lib/api/comment.ts";
import type { MarkdownMention } from "#lib/api/markupMentions.ts";

vi.mock("#lib/api/cob.ts", () => ({
	createCob: vi.fn(async () => from),
	updateCob: vi.fn(async (_agent, _knot, _from, mutate) => ({ ...from, value: mutate(stored) }))
}));
let tfm = true;
vi.mock("#lib/api/knot.ts", () => ({ mentionsSupported: vi.fn(async () => tfm) }));
vi.mock("#lib/api/write.ts", () => ({ putRecord: vi.fn(async () => from) }));
vi.mock("#lib/api/markupBlobs.ts", () => ({ filterBlobsFromMarkdown: vi.fn() }));

const agent = {} as OAuthUserAgent;
const target = { knot: knotOf("knot.example.com"), private: true };
const from = {
	uri: atUriOf("at://did:plc:repo/org.tangled.feed.comment/12"),
	cid: cidOf("bafyreistored" + "a".repeat(46))
};
const mention: MarkdownMention = {
	$type: "org.tangled.markup.markdown#mentionUser",
	handle: "ada.test",
	did: "did:plc:original"
};
const stored: CommentRecord = {
	$type: "org.tangled.feed.comment",
	subject: { $type: "com.atproto.repo.strongRef", ...from },
	body: { $type: "org.tangled.markup.markdown", text: "@ada.test", mentions: [mention] },
	createdAt: "2026-01-01T00:00:00Z"
};

describe("comment mention writes", () => {
	it("pins prepared mentions on both knot and PDS comments", async () => {
		const draft = { subject: from, text: "@ada.test", mentions: [mention] };
		const knotSaved = await createComment(agent, target, draft);
		const pdsSaved = await putComment(agent, recordKeyOf("12"), draft);
		expect(knotSaved.value.body.mentions).toEqual([mention]);
		expect(pdsSaved.value.body.mentions).toEqual([mention]);
	});

	it("replaces the mention list on edit without losing other record fields", async () => {
		const edited = await editComment(agent, target, from, "plain", undefined, []);
		expect(edited.value).toMatchObject({
			subject: stored.subject,
			createdAt: stored.createdAt,
			body: { text: "plain" }
		});
		expect(edited.value.body.mentions).toBeUndefined();
	});

	it("leaves mentions out on a knot without tfm", async () => {
		tfm = false;
		const saved = await createComment(agent, target, {
			subject: from,
			text: "@ada.test",
			mentions: [mention]
		});
		tfm = true;
		expect(saved.value.body.mentions).toBeUndefined();
	});
});
