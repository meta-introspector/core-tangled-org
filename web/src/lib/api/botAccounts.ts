import type { Did } from "@atcute/lexicons/syntax";
import { cached, invalidate } from "#lib/api/cache.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { PROFILE_COLLECTION } from "#lib/api/profile.ts";
import { BULK_LIMIT, getProfiles, type ProfileRecord } from "#lib/api/records.ts";

export const isBotProfile = (profile?: ProfileRecord | null): boolean =>
	profile?.labels?.values.some((label) => label.val === "bot") ?? false;

export const BOT_LOOKUP = Symbol("bot account lookup");

const botKey = (ctx: BobbinContext, did: Did) => `bot:${ctx.serviceUrl}:${did}`;

export const invalidateBotLookup = (ctx: BobbinContext, did: Did) => invalidate(botKey(ctx, did));

export function createBotLookup(ctx: BobbinContext) {
	let pending = new Set<string>();
	let request: Promise<Set<string>> | undefined;

	function load(uri: string) {
		if (!request || pending.size >= BULK_LIMIT) {
			const batch = new Set<string>();
			pending = batch;
			request = Promise.resolve().then(async () => {
				if (pending === batch) request = undefined;
				const { items } = await getProfiles(ctx, [...batch]);
				return new Set(
					items.filter((item) => isBotProfile(item.value)).map((item) => item.uri)
				);
			});
		}
		pending.add(uri);
		return request.then((bots) => bots.has(uri));
	}

	return (did: Did) => {
		const uri = `at://${did}/${PROFILE_COLLECTION}/self`;
		return cached(botKey(ctx, did), 60_000, () => load(uri));
	};
}
