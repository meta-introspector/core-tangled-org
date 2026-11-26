import type MarkdownIt from "markdown-it";
import { isDid, parseCanonicalResourceUri } from "@atcute/lexicons/syntax";
import type * as Markdown from "#lib/api/lexicons/types/org/tangled/markup/markdown.ts";

export type MarkdownMention = NonNullable<Markdown.Main["mentions"]>[number];

export const mentionLabel = (mention: MarkdownMention): string =>
	mention.$type === "org.tangled.markup.markdown#mentionUser"
		? `@${mention.handle.toLowerCase()}`
		: `#${mention.label}`;

export const mentionKey = (label: string): string =>
	label.startsWith("@") ? label.toLowerCase() : label;

const USER = /^@(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z][a-zA-Z0-9-]*\b/;
const RECORD = /^#[\p{L}\p{N}](?:[\p{L}\p{N}._/-]*[\p{L}\p{N}])?/u;

const mentionHref = (mention: MarkdownMention): string | undefined => {
	if (mention.$type === "org.tangled.markup.markdown#mentionUser")
		return isDid(mention.did) ? `/${encodeURIComponent(mention.did)}` : undefined;
	try {
		const { repo, collection, rkey } = parseCanonicalResourceUri(mention.record.uri);
		if (!isDid(repo) || collection !== "org.tangled.track.ticket") return;
		// the issue route redirects pulls, so the binding needs no mutable type metadata
		return `/${encodeURIComponent(repo)}/issues/${encodeURIComponent(rkey)}`;
	} catch {
		return undefined;
	}
};

export const mentions = (md: MarkdownIt): void => {
	md.inline.ruler.before("link", "mention", (state, silent) => {
		if ((state as unknown as { linkLevel: number }).linkLevel > 0) return false;
		const char = state.src[state.pos];
		if (char !== "@" && char !== "#") return false;
		const before = state.pos === 0 ? " " : state.src[state.pos - 1];
		if (!/[\s([{>"'*,;:!?_~]/.test(before)) return false;
		const match = (char === "@" ? USER : RECORD).exec(state.src.slice(state.pos, state.posMax));
		if (!match) return false;
		if (!silent) state.push("mention", "", 0).content = match[0];
		state.pos += match[0].length;
		return true;
	});
	md.renderer.rules.mention = (tokens, index, _options, env) => {
		const text = tokens[index].content;
		const bound: MarkdownMention | undefined = env.mentions?.get(mentionKey(text));
		// file Markdown has no record metadata and keeps its existing handle links.
		// so do records from before mentions were stored, and new records whose
		// handles all failed to resolve, since an empty list isn't written
		const href = bound
			? mentionHref(bound)
			: env.mentions === undefined && text.startsWith("@")
				? `/${text.slice(1)}`
				: undefined;
		return href
			? `<a href="${md.utils.escapeHtml(href)}" class="mention">${md.utils.escapeHtml(text)}</a>`
			: md.utils.escapeHtml(text);
	};
};
