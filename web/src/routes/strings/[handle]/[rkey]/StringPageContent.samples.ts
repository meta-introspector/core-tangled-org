import { NO_COMMENTS } from "#lib/components/comment/comments.ts";
import { codeBlob, codeRecord } from "#lib/components/strings/StringView.samples.ts";
import type { StringPage } from "./+page.server";

export const stringPage: StringPage = {
	ownerHandle: "alice.tangled.org",
	ownerDid: "did:plc:alice",
	rkey: "3l7abc",
	uri: "at://did:plc:alice/org.tangled.snippet.string/3l7abc",
	string: codeRecord,
	preview: codeBlob.contents ?? "",
	editContents: null,
	blob: codeBlob,
	comments: NO_COMMENTS,
	isOwner: true
};
