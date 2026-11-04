import { codeBlob, codeRecord } from "#lib/components/strings/StringView.samples.ts";
import type { StringPage } from "./+page.server";

export const stringPage: StringPage = {
	ownerHandle: "alice.tangled.org",
	ownerDid: "did:plc:alice",
	rkey: "3l7abc",
	uri: "at://did:plc:alice/org.tangled.snippet.string/3l7abc",
	string: codeRecord,
	contents: codeBlob.contents,
	blob: codeBlob,
	comments: [],
	isOwner: true
};
