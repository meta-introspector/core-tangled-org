import { ok } from "@atcute/client";
import { mainSchema as uploadBlobSchema } from "@atcute/atproto/types/repo/uploadBlob";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createClient } from "#lib/auth/agent.ts";
import { FOLLOW_VIEWER, STAR_VIEWER } from "#lib/api/descriptors.ts";
import { enrich, target } from "#lib/api/enrich.ts";
import { jsonGet } from "#lib/api/_request.ts";
import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { nsidOf, recordKeyOf, type Cid } from "#lib/api/syntax.ts";
import { createRecord, putRecord, readRecord, type WrittenRecord } from "#lib/api/write.ts";
import type * as OrgTangledActorGetTrending from "#lib/api/lexicons/types/org/tangled/actor/getTrending.ts";
import type { ProfileRecord } from "#lib/api/records.ts";

export const PROFILE_COLLECTION = "org.tangled.actor.profile";

export const PROFILE_LIMITS = { description: 256, pronouns: 30, location: 40 } as const;

const AVATAR_TYPES: Record<string, true> = { "image/png": true, "image/jpeg": true };
const MAX_AVATAR_BYTES = 1_000_000;

export const getTrending = (ctx: BobbinContext, init?: XrpcRequestInit) =>
	jsonGet<OrgTangledActorGetTrending.$output>(ctx, "org.tangled.actor.getTrending", {}, init);

export const getTrendingWithViewerState = (
	ctx: BobbinContext,
	viewer: string,
	init?: XrpcRequestInit
) =>
	enrich<OrgTangledActorGetTrending.$output>(
		ctx,
		{
			xrpc: "org.tangled.actor.getTrending",
			viewer,
			enrich: [target(FOLLOW_VIEWER, ["people[].did"]), target(STAR_VIEWER, ["repos[].did"])]
		},
		init
	);

export const avatarProblem = (image: Blob): string | undefined => {
	if (!AVATAR_TYPES[image.type]) return "Choose a PNG or JPEG image.";
	if (image.size > MAX_AVATAR_BYTES) return "Profile pictures must be 1 MB or smaller.";
	return undefined;
};

export const uploadProfileAvatar = async (
	agent: OAuthUserAgent,
	image: Blob
): Promise<NonNullable<ProfileRecord["avatar"]>> => {
	const problem = avatarProblem(image);
	if (problem) throw new Error(problem);

	const rpc = createClient(agent);
	const { blob } = await ok(rpc.call(uploadBlobSchema, { input: image }));
	return blob;
};

const collection = nsidOf(PROFILE_COLLECTION);
const self = recordKeyOf("self");

export const readProfile = (agent: OAuthUserAgent) =>
	readRecord<ProfileRecord>(agent, collection, self);

export const createProfile = (agent: OAuthUserAgent, record: ProfileRecord) =>
	createRecord(agent, collection, record, self);

export const putProfile = (
	agent: OAuthUserAgent,
	record: ProfileRecord,
	swapRecord?: Cid
): Promise<WrittenRecord> => putRecord(agent, collection, self, record, swapRecord);

export const hasProfile = async (agent: OAuthUserAgent): Promise<boolean> =>
	(await readProfile(agent)) !== null;

// the counterpart of the home page's getProfile check that sends new users to
// /welcome; accounts nobody logs into as themselves get their profile written here
export const ensureProfile = async (
	agent: OAuthUserAgent,
	record: ProfileRecord
): Promise<void> => {
	if (await hasProfile(agent)) return;
	await putProfile(agent, record);
};
