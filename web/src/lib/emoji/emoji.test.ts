import { describe, it, expect } from "vitest";
import { isEmoji, normalizeEmoji, loadEmoji, searchEmoji, type EmojiSection } from "./emoji";
import { DEFAULT_REACTION_KINDS } from "$lib/components/reaction/reactions";

let cached: EmojiSection[] | undefined;
const sections = async () => (cached ??= await loadEmoji());

describe("isEmoji", () => {
	it("accepts the shapes an emoji comes in", () => {
		expect(isEmoji("👍")).toBe(true);
		expect(isEmoji("❤️")).toBe(true);
		expect(isEmoji("👋🏽")).toBe(true);
		expect(isEmoji("👨‍👩‍👧‍👦")).toBe(true);
		expect(isEmoji("🇫🇷")).toBe(true);
		expect(isEmoji("🏴󠁧󠁢󠁷󠁬󠁳󠁿")).toBe(true);
		expect(isEmoji("1️⃣")).toBe(true);
	});

	it("rejects text that merely contains one", () => {
		expect(isEmoji("nice 👍")).toBe(false);
		expect(isEmoji("👍👍")).toBe(false);
		expect(isEmoji("👍 ")).toBe(false);
	});

	it("rejects the characters \\p{Emoji} would wrongly accept", () => {
		expect(isEmoji("1")).toBe(false);
		expect(isEmoji("#")).toBe(false);
		expect(isEmoji("*")).toBe(false);
	});

	it("rejects plain text and oversized input", () => {
		expect(isEmoji("")).toBe(false);
		expect(isEmoji("lgtm")).toBe(false);
		expect(isEmoji("👍".repeat(20))).toBe(false);
		expect(isEmoji("‍".repeat(30))).toBe(false);
	});

	it("rejects anything that is not a string", () => {
		expect(isEmoji(undefined)).toBe(false);
		expect(isEmoji(null)).toBe(false);
		expect(isEmoji(42)).toBe(false);
		expect(isEmoji({ toString: () => "👍" })).toBe(false);
	});
});

describe("normalizeEmoji", () => {
	it("drops the variation selector an emoji does not need", () => {
		expect(normalizeEmoji("👍️")).toBe("👍");
	});

	it("keeps it where it carries meaning", () => {
		// ❤ renders as a black text glyph without the selector, so it is a different character
		expect(normalizeEmoji("❤️")).toBe("❤️");
	});

	it("is idempotent", () => {
		const once = normalizeEmoji("👍️");
		expect(normalizeEmoji(once)).toBe(once);
	});
});

describe("loadEmoji", () => {
	it("orders the sections for a picker, people first", async () => {
		const keys = (await sections()).map((section) => section.key);
		expect(keys).toEqual([
			"people",
			"nature",
			"food",
			"activity",
			"places",
			"objects",
			"symbols",
			"flags"
		]);
	});

	it("hands back only normalized, valid emoji", async () => {
		const chars = (await sections()).flatMap((section) => section.emojis.map((e) => e.char));
		expect(chars.length).toBeGreaterThan(1500);
		expect(chars.filter((char) => !isEmoji(char))).toEqual([]);
		expect(chars.filter((char) => normalizeEmoji(char) !== char)).toEqual([]);
	});

	it("contains every default reaction, spelled the way we store it", async () => {
		const chars = new Set((await sections()).flatMap((s) => s.emojis.map((e) => e.char)));
		for (const kind of DEFAULT_REACTION_KINDS) expect(chars.has(kind)).toBe(true);
	});

	it("leaves out the components, which are modifiers rather than emoji", async () => {
		const chars = new Set((await sections()).flatMap((s) => s.emojis.map((e) => e.char)));
		expect(chars.has("🏻")).toBe(false);
		expect(chars.has("🦰")).toBe(false);
	});
});

describe("searchEmoji", () => {
	it("finds an emoji by a keyword that is not in its name", async () => {
		expect(searchEmoji(await sections(), "tada")[0].char).toBe("🎉");
	});

	it("puts an exact name first", async () => {
		expect(searchEmoji(await sections(), "rocket")[0].char).toBe("🚀");
	});

	it("ranks an exact keyword above a name that only starts the same way", async () => {
		// 🍭 is "lollipop"; several faces carry "lol" as a keyword, and one of those should win
		expect(searchEmoji(await sections(), "lol").slice(0, 5)).toContainEqual(
			expect.objectContaining({ char: "😆" })
		);
	});

	it("matches a word inside a name", async () => {
		const chars = searchEmoji(await sections(), "cat").map((e) => e.char);
		expect(chars).toContain("🐈");
	});

	it("resolves a pasted emoji to itself", async () => {
		expect(searchEmoji(await sections(), "🚀")).toEqual([
			expect.objectContaining({ char: "🚀" })
		]);
	});

	it("returns nothing for an empty query", async () => {
		expect(searchEmoji(await sections(), "   ")).toEqual([]);
	});
});
