import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { PROFILE_COLLECTION } from "#lib/api/profile.ts";
import { loadProfile, writeProfile } from "#lib/api/profileSettings.ts";
import type { ProfileRecord } from "#lib/api/records.ts";

export const PINNED_LIMIT = 6;

type PinnedKey = NonNullable<ProfileRecord["pinnedRepositories"]>[number];

export const pinnedWith = (
	current: ProfileRecord | null,
	key: string,
	pinned: boolean
): ProfileRecord => {
	const existing = (current?.pinnedRepositories ?? []).filter((entry) => entry !== key);
	if (pinned && existing.length >= PINNED_LIMIT) {
		throw new Error(
			`Unpin a repository first. Profiles show up to ${PINNED_LIMIT} pinned repositories.`
		);
	}
	const next = pinned ? [...existing, key as PinnedKey] : existing;
	const { pinnedRepositories: _pinnedRepositories, ...rest } = current ?? {};
	return {
		...rest,
		$type: PROFILE_COLLECTION,
		...(next.length > 0 ? { pinnedRepositories: next } : {})
	};
};

export const setRepositoryPinned = async (
	ctx: BobbinContext,
	agent: OAuthUserAgent,
	ownerDid: Did,
	key: string,
	pinned: boolean
): Promise<ProfileRecord> => {
	const ownerAgent =
		agent.sub === ownerDid ? agent : await getOrCreateDelegatedSession(agent, ownerDid);
	const current = await loadProfile(ctx, ownerDid);
	return writeProfile(ctx, ownerAgent, pinnedWith(current, key, pinned));
};
