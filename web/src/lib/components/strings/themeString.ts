import { isActorIdentifier, isRecordKey, parseResourceUri } from "@atcute/lexicons/syntax";
import { MAX_THEME_BYTES, validateCSS } from "#lib/customTheme.ts";
import type { Fetch } from "#lib/fetch.ts";
import { readTextCapped } from "#lib/publicFetch.ts";
import { stringRawHref } from "#lib/components/strings/urls.ts";

export const THEME_FILENAME = "tangled-theme.css";

export const isThemeFilename = (name: string) =>
	name === THEME_FILENAME || name.endsWith(`.${THEME_FILENAME}`);

const invalidReference = () => new Error("Enter a string URL, owner/rkey or at:// URI.");

function stringParts(reference: string) {
	if (reference.length > 4096) throw invalidReference();
	const text = reference.trim();
	if (text.startsWith("at://")) {
		let uri;
		try {
			uri = parseResourceUri(text);
		} catch {
			throw invalidReference();
		}
		if (uri.collection !== "org.tangled.snippet.string" || !uri.rkey || uri.fragment) {
			throw invalidReference();
		}
		return [uri.repo, uri.rkey];
	}
	if (/^https?:\/\//i.test(text) || text.startsWith("/strings/")) {
		// never fetch the host from a pasted link
		const url = URL.parse(text, "https://tangled.org");
		const match = url?.pathname.match(/^\/strings\/([^/]+)\/([^/]+)(?:\/raw)?\/?$/);
		if (!match) throw invalidReference();
		return [decodeURIComponent(match[1]), decodeURIComponent(match[2])];
	}
	return text.split("/");
}

export async function readThemeString(reference: string, fetch: Fetch, signal?: AbortSignal) {
	const [owner, rkey, ...extra] = stringParts(reference);
	if (extra.length || !isActorIdentifier(owner) || !isRecordKey(rkey)) {
		throw invalidReference();
	}
	const response = await fetch(
		stringRawHref(encodeURIComponent(owner), encodeURIComponent(rkey)),
		{
			redirect: "error",
			signal
		}
	);
	if (response.status === 404) throw new Error("String not found. Check the link.");
	if (!response.ok) throw new Error(`Could not read the string (HTTP ${response.status}).`);
	// the editor checks permission before it previews these urls
	return validateCSS(await readTextCapped(response, MAX_THEME_BYTES), true);
}
