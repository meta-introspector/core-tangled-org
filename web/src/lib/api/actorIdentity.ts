import { isDid } from "@atcute/lexicons/syntax";
import { jsonGet } from "#lib/api/_request.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import type { $output } from "#lib/api/lexicons/types/org/tangled/temp/identity/resolveActor.ts";
import { didTag, identifierTag, lookups } from "#lib/api/lookupCache.ts";
import type { RepoView } from "#lib/api/records.ts";
import { didFromUri } from "#lib/api/uri.ts";

export const RESOLVE_ACTOR = "org.tangled.temp.identity.resolveActor";

export type ActorResolution = Omit<$output, "repo"> & { repo?: RepoView };

export const resolveActor = (ctx: BobbinContext, identifier: string, name?: string) => {
	const key = JSON.stringify([
		ctx.serviceUrl,
		isDid(identifier) ? identifier : identifier.toLowerCase(),
		name?.toLowerCase()
	]);
	return lookups.lookup(
		`actor:${key}`,
		[identifierTag(identifier)],
		() => jsonGet<ActorResolution>(ctx, RESOLVE_ACTOR, { identifier, name }),
		({ actor, repo }) => [didTag(actor.did), ...(repo ? [didTag(didFromUri(repo.uri))] : [])]
	);
};
