import MarkdownIt from "markdown-it";
import type Token from "markdown-it/lib/token.mjs";
import { full as emoji } from "markdown-it-emoji";

const md = new MarkdownIt({ html: true }).use(emoji);

const inlineText = (tokens: Token[]): string =>
	tokens
		.map((token) => {
			switch (token.type) {
				case "text":
				case "code_inline":
				case "emoji":
					return token.content;
				case "image":
					return inlineText(token.children ?? []);
				case "softbreak":
				case "hardbreak":
					return " ";
				default:
					return "";
			}
		})
		.join("");

export const markdownToText = (source: string): string =>
	md
		.parse(source, {})
		.map((token) => {
			if (token.type === "inline") return inlineText(token.children ?? []);
			if (token.type === "fence" || token.type === "code_block") return token.content;
			return "";
		})
		.filter(Boolean)
		.join(" ")
		.replace(/\s+/g, " ")
		.trim();

export const summarize = (source: string, limit = 160): string => {
	const text = markdownToText(source);
	return text.length > limit ? `${text.slice(0, limit - 1).trimEnd()}…` : text;
};
