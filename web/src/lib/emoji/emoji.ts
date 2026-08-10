export interface Emoji {
	char: string;
	label: string;
	tags: string[];
}

export interface EmojiSection {
	key: string;
	label: string;
	emojis: Emoji[];
}

interface CompactEmoji {
	unicode: string;
	label: string;
	tags?: string[];
	group?: number;
	order?: number;
}

// emojibase's groups, folded into the sections a picker actually wants. group 2 is the
// components — skin tones, hair styles — which are modifiers, not emoji anyone reacts with.
const SECTIONS: { key: string; label: string; groups: number[] }[] = [
	{ key: "people", label: "Smileys & People", groups: [0, 1] },
	{ key: "nature", label: "Animals & Nature", groups: [3] },
	{ key: "food", label: "Food & Drink", groups: [4] },
	{ key: "activity", label: "Activity", groups: [6] },
	{ key: "places", label: "Travel & Places", groups: [5] },
	{ key: "objects", label: "Objects", groups: [7] },
	{ key: "symbols", label: "Symbols", groups: [8] },
	{ key: "flags", label: "Flags", groups: [9] }
];

/** One emoji, one spelling. U+FE0F only asks for the colourful rendering, and something that
 *  already defaults to it does not need the ask — but the two strings are not equal, so 👍 from
 *  the dataset and 👍 from an older record would otherwise count as two different reactions. */
export function normalizeEmoji(raw: string): string {
	return raw.normalize("NFC").replace(/(\p{Emoji_Presentation})️/gu, "$1");
}

// \p{Emoji} is useless as a test: it matches the digits, `#` and `*`, because those carry a
// keycap form. Extended_Pictographic is the property that means "a picture", and the rest of
// this covers the sequences built on top of it.
const REGIONAL_PAIR = "\\p{RI}\\p{RI}";
const KEYCAP = "[0-9#*]\\uFE0F?\\u20E3";
const TAG_SEQUENCE = "(?:[\\u{E0020}-\\u{E007E}]+\\u{E007F})";
const PICTOGRAPH = `\\p{Extended_Pictographic}\\uFE0F?(?:\\p{Emoji_Modifier})?${TAG_SEQUENCE}?`;
const ONE_EMOJI = new RegExp(
	`^(?:${REGIONAL_PAIR}|${KEYCAP}|(?:${PICTOGRAPH})(?:\\u200D(?:${PICTOGRAPH}|${REGIONAL_PAIR}))*)$`,
	"u"
);
// the longest sequences in the dataset are the tag flags, at 14 code units
const MAX_LENGTH = 32;

/** Whether a string is exactly one emoji. Anything a PDS hands us is user input: a record can
 *  carry a sentence, a zero-width joiner bomb, or a number, and none of those may reach the bar. */
export function isEmoji(raw: unknown): boolean {
	if (typeof raw !== "string" || raw.length === 0 || raw.length > MAX_LENGTH) return false;
	return ONE_EMOJI.test(raw.normalize("NFC"));
}

let pending: Promise<EmojiSection[]> | undefined;

/** The dataset is 85 kB gzipped, so it loads on demand and only once. */
export function loadEmoji(): Promise<EmojiSection[]> {
	pending ??= import("emojibase-data/en/compact.json").then((mod) => {
		const raw = mod.default as unknown as CompactEmoji[];
		const byGroup = new Map<number, CompactEmoji[]>();
		for (const entry of raw) {
			if (entry.group === undefined) continue;
			const bucket = byGroup.get(entry.group);
			if (bucket) bucket.push(entry);
			else byGroup.set(entry.group, [entry]);
		}
		return SECTIONS.map(({ key, label, groups }) => ({
			key,
			label,
			emojis: groups
				.flatMap((group) => byGroup.get(group) ?? [])
				.sort((a, b) => (a.order ?? 0) - (b.order ?? 0))
				.map((entry) => ({
					char: normalizeEmoji(entry.unicode),
					label: entry.label,
					tags: entry.tags ?? []
				}))
		}));
	});
	return pending;
}

function score(emoji: Emoji, query: string): number {
	const label = emoji.label.toLowerCase();
	if (label === query) return 0;
	// an exact keyword beats a name that merely starts the same way: "lol" means 😆, not 🍭
	if (emoji.tags.some((tag) => tag === query)) return 1;
	if (label.startsWith(query)) return 2;
	if (label.split(/[\s-]+/).some((word) => word.startsWith(query))) return 3;
	if (emoji.tags.some((tag) => tag.startsWith(query))) return 4;
	if (label.includes(query)) return 5;
	return -1;
}

export function searchEmoji(sections: EmojiSection[], query: string): Emoji[] {
	const needle = query.trim().toLowerCase();
	if (needle === "") return [];

	// pasting an emoji into the field should find that emoji, not every name containing it
	if (isEmoji(needle)) {
		const wanted = normalizeEmoji(needle);
		const hit = sections.flatMap((section) => section.emojis).find((e) => e.char === wanted);
		if (hit) return [hit];
	}

	const hits: { emoji: Emoji; rank: number; order: number }[] = [];
	let order = 0;
	for (const section of sections) {
		for (const emoji of section.emojis) {
			const rank = score(emoji, needle);
			if (rank !== -1) hits.push({ emoji, rank, order });
			order++;
		}
	}
	return hits.sort((a, b) => a.rank - b.rank || a.order - b.order).map((hit) => hit.emoji);
}
