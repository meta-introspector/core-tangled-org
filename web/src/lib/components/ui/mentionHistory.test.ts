import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createBobbinClient, MENTION_HISTORY_PREF } from "#lib/api/client.ts";
import type { MentionHistory } from "#lib/api/preferences.ts";
import {
	frequentMentions,
	rememberMentions,
	syncMentionHistory
} from "#lib/components/ui/mentionHistory.ts";
import type { Fetch } from "#lib/fetch.ts";
import type { MarkdownMention } from "#lib/markup/mentions.ts";
import { jsonResponse } from "#lib/testing/response.ts";

const viewer = "did:plc:viewer";
const key = `tangled.mentionHistory.${viewer}`;
const alice = {
	$type: "org.tangled.markup.markdown#mentionUser",
	did: "did:plc:alice",
	handle: "alice.test"
} satisfies MarkdownMention;
const time = "2026-11-01T00:00:00.000Z";
const entry = { did: alice.did, handle: alice.handle, count: 3, lastMentionedAt: time } as const;

const browserStorage = () => {
	const data = new Map<string, string>();
	return {
		getItem: (k: string) => data.get(k) ?? null,
		setItem: (k: string, value: string) => data.set(k, value)
	};
};

const storedHistory = (
	items: MentionHistory["items"],
	writers: MentionHistory["writers"] = []
) => ({ $type: MENTION_HISTORY_PREF, items, writers });

interface PocketOptions {
	beforePut?: () => void | Promise<void>;
	lostResponse?: boolean;
	swaps?: boolean;
}

const testPocket = (options: PocketOptions = {}) => {
	const knots = { $type: "org.tangled.temp.actor.defs#savedKnotPref", items: [] };
	let prefs: unknown[] = [knots];
	let rev = 0;
	let puts = 0;
	const fetch: Fetch = async (url, init) => {
		if (String(url).endsWith("getPreferences")) {
			return jsonResponse({
				preferences: prefs,
				...(options.swaps === false ? {} : { rev: String(rev) })
			});
		}
		puts++;
		await options.beforePut?.();
		const next = JSON.parse(String(init?.body));
		if (next.swapRev !== String(rev))
			return jsonResponse({ error: "InvalidSwap", message: "revision changed" }, 400);
		prefs = next.preferences;
		rev++;
		if (options.lostResponse && puts === 1) throw new TypeError("connection lost");
		return new Response(null, { status: 200 });
	};
	return {
		ctx: createBobbinClient({ serviceUrl: "https://bobbin.test", fetch }),
		set: (history: MentionHistory) => {
			prefs = [knots, storedHistory(history.items, history.writers)];
			rev++;
		},
		get puts() {
			return puts;
		},
		get prefs() {
			return prefs;
		},
		knots
	};
};

beforeEach(() => {
	vi.stubGlobal("localStorage", browserStorage());
});

afterEach(() => vi.unstubAllGlobals());

describe("mention history sync", () => {
	it("imports legacy counts once and restores them in another browser", async () => {
		localStorage.setItem(
			key,
			JSON.stringify([{ did: alice.did, handle: alice.handle, count: 2 }])
		);
		expect(frequentMentions(viewer)[0].count).toBe(2);
		await rememberMentions(viewer, [alice, alice]);
		const pocket = testPocket();
		await syncMentionHistory(pocket.ctx, viewer);
		expect(frequentMentions(viewer)[0].count).toBe(3);
		expect(pocket.prefs).toContainEqual(pocket.knots);

		vi.stubGlobal("localStorage", browserStorage());
		expect(frequentMentions(viewer)).toEqual([]);
		await syncMentionHistory(pocket.ctx, viewer);
		expect(frequentMentions(viewer)[0]).toMatchObject({ did: alice.did, count: 3 });
		expect(frequentMentions("did:plc:another")).toEqual([]);
		expect(pocket.puts).toBe(1);
	});

	it("preserves another browser's counts and a comment recorded during a swap retry", async () => {
		await rememberMentions(viewer, [alice]);
		const pocket = testPocket({
			beforePut: async () => {
				if (pocket.puts !== 1) return;
				pocket.set({ items: [entry], writers: [{ id: "other-browser", sequence: 1 }] });
				await rememberMentions(viewer, [alice]);
			}
		});
		await expect(syncMentionHistory(pocket.ctx, viewer)).resolves.toBe(true);
		expect(frequentMentions(viewer)[0].count).toBe(5);
		await expect(syncMentionHistory(pocket.ctx, viewer)).resolves.toBe(false);
		expect(pocket.prefs[1]).toMatchObject({ items: [{ count: 5 }] });
		expect(pocket.puts).toBe(3);
	});

	it("does not count a batch twice when Pocket saved it before the connection dropped", async () => {
		await rememberMentions(viewer, [alice]);
		const pocket = testPocket({ lostResponse: true });
		await expect(syncMentionHistory(pocket.ctx, viewer)).rejects.toThrow("connection lost");
		expect(frequentMentions(viewer)[0].count).toBe(1);
		await syncMentionHistory(pocket.ctx, viewer);
		expect(frequentMentions(viewer)[0].count).toBe(1);
		expect(pocket.puts).toBe(1);
	});

	it("keeps pending counts locally when Pocket cannot compare revisions", async () => {
		await rememberMentions(viewer, [alice]);
		const pocket = testPocket({ swaps: false });
		await expect(syncMentionHistory(pocket.ctx, viewer)).rejects.toThrow("concurrent");
		expect(frequentMentions(viewer)[0].count).toBe(1);
		expect(pocket.puts).toBe(0);
	});
});
