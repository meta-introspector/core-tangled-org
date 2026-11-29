import {
	isActorIdentifier,
	isCanonicalResourceUri,
	isDid,
	isRecordKey,
	parseCanonicalResourceUri,
	parseResourceUri,
	type ActorIdentifier,
	type Did,
	type ParsedResourceUri
} from "@atcute/lexicons/syntax";
import { error } from "@sveltejs/kit";
import { buildUrl, tryHostForKnot } from "#lib/api/_request.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { COMMENT_COLLECTION, type CommentRecord } from "#lib/api/comment.ts";
import { profileIdentifier, resolveMiniDoc } from "#lib/api/identity.ts";
import { httpStatusFor } from "#lib/api/load.ts";
import {
	getRepoByRepoDid,
	getTicketView,
	listPatches,
	type PatchRecord,
	type StarRecord
} from "#lib/api/records.ts";
import { resolveRepoByRepoDid } from "#lib/api/repo.ts";
import { nsidOf } from "#lib/api/syntax.ts";
import { TICKET_COLLECTION } from "#lib/api/ticket.ts";
import { publicOnly, readTextCapped } from "#lib/publicFetch.ts";

const STRING = "org.tangled.snippet.string";
const STAR = "org.tangled.feed.star";
const PATCH = "org.tangled.review.patch";
const missing = (status: number) => [400, 401, 403, 404, 410].includes(status);
const segment = (actor: ActorIdentifier) => actor.replaceAll("%", "%25");
const repoPath = (owner: string, name: string) =>
	isActorIdentifier(owner) && isRecordKey(name)
		? `/${segment(owner)}/${name.toLowerCase()}`
		: null;

const repository = async (ctx: BobbinContext, did: Did, suffix = "") => {
	const repo = await resolveRepoByRepoDid(ctx, did);
	const path = repo && repoPath(repo.owner, repo.name);
	return path && path + suffix;
};

const ticket = async (ctx: BobbinContext, did: Did, key: string) => {
	const uri = `at://${did}/${TICKET_COLLECTION}/${key}`;
	const view = await getTicketView(ctx, uri);
	if (view.uri !== uri || view.repo.did !== did) return null;
	const { owner, slug } = view.repo;
	const path = repoPath(profileIdentifier(owner.handle, owner.did), slug);
	return path && `${path}/${view.targetBranch ? `pulls/${key}/latest` : `issues/${key}`}`;
};

const getPublicRecord = async (
	ctx: BobbinContext,
	service: string,
	repo: Did,
	collection: string,
	rkey: string
): Promise<CommentRecord | PatchRecord | StarRecord | null> => {
	const url = buildUrl(service, nsidOf("com.atproto.repo.getRecord"), { repo, collection, rkey });
	const res = await publicOnly(ctx.fetch)(url, { signal: AbortSignal.timeout(2_000) });
	if (!res.ok) {
		await res.body?.cancel();
		if (missing(res.status)) return null;
		throw new Error("Record service unavailable");
	}
	const record = JSON.parse(await readTextCapped(res, 2 * 1024 * 1024));
	return record?.uri === `at://${repo}/${collection}/${rkey}` &&
		record.value?.$type === collection
		? record.value
		: null;
};

const subjectPath = async (ctx: BobbinContext, uri: unknown, comment?: string) => {
	if (!isCanonicalResourceUri(uri)) return null;
	const { repo, collection, rkey } = parseCanonicalResourceUri(uri);
	if (collection === STRING) {
		const path = `/strings/${segment(repo)}/${rkey}`;
		return comment ? `${path}#comment-${comment}` : path;
	}
	if (!comment || collection !== TICKET_COLLECTION) return null;
	const path = await ticket(ctx, repo, rkey);
	return path && `${path}#comment-${comment}`;
};

const destination = async (
	ctx: BobbinContext,
	{ repo, collection, rkey, fragment }: ParsedResourceUri
) => {
	if (fragment) return null;
	const actor = `/${segment(repo)}`;
	let identity: ReturnType<typeof resolveMiniDoc>;
	const doc = () => (identity ??= resolveMiniDoc(ctx, repo));
	const did = async () => (isDid(repo) ? repo : (await doc()).did);
	switch (collection) {
		case undefined:
			return (await repository(ctx, await did())) ?? actor;
		case "org.tangled.actor.profile":
			return !rkey || rkey === "self" ? actor : null;
		case "org.tangled.repo.declaration":
			return rkey ? `${actor}/${rkey}` : `${actor}?tab=repos`;
		case STRING:
			return rkey ? `/strings${actor}/${rkey}` : `${actor}?tab=strings`;
		case "org.tangled.graph.follow":
			return !rkey ? `${actor}?tab=following` : isDid(rkey) ? `/${segment(rkey)}` : null;
		case "org.tangled.graph.vouch":
			return rkey ? null : `${actor}?tab=vouches`;
		case "org.tangled.repo.manifest":
			return !rkey || rkey === "self" ? repository(ctx, await did()) : null;
		case "org.tangled.git.refs":
			return !rkey || rkey === "self" ? repository(ctx, await did(), "/branches") : null;
		case "org.tangled.repo.artifact":
			return repository(ctx, await did(), rkey ? `/artifacts/${rkey}` : "/tags");
		case TICKET_COLLECTION:
			return rkey ? ticket(ctx, await did(), rkey) : repository(ctx, await did(), "/issues");
		case STAR:
		case PATCH:
		case COMMENT_COLLECTION:
			if (rkey) break;
			if (collection === STAR) return `${actor}?tab=starred`;
			return collection === PATCH ? repository(ctx, await did(), "/pulls") : null;
		default:
			return null;
	}

	const author = await did();
	const view =
		collection === STAR
			? null
			: await getRepoByRepoDid(ctx, author).catch((cause) => {
					if (missing(httpStatusFor(cause))) return null;
					throw cause;
				});
	const knot = tryHostForKnot(view?.knot);
	if (!knot && collection === PATCH) return null;
	const identityDoc = knot ? null : await doc();
	const service = knot ? `https://${knot}` : identityDoc?.did === author ? identityDoc.pds : null;
	if (!service) return null;
	const record = await getPublicRecord(ctx, service, author, collection, rkey);
	switch (record?.$type) {
		case STAR: {
			const { subject } = record;
			if (subject?.$type === "org.tangled.feed.star#repo" && isDid(subject.identity))
				return repository(ctx, subject.identity);
			return subject?.$type === "org.tangled.feed.star#record"
				? subjectPath(ctx, subject.record?.uri)
				: null;
		}
		case PATCH: {
			if (!view || !isRecordKey(record.ticket)) return null;
			const uri = `at://${author}/${PATCH}/${rkey}`;
			const { items } = await listPatches(
				ctx,
				`at://${author}/${TICKET_COLLECTION}/${record.ticket}`
			);
			const version = items.findIndex((item) => item.uri === uri);
			const { owner, name } = view.value.declaration;
			const path = repoPath(owner, name);
			return version < 0 || !path ? null : `${path}/pulls/${record.ticket}/${version}`;
		}
		case "org.tangled.feed.comment": {
			const subject = record.subject as { $type?: string; uri?: unknown } | undefined;
			return !subject?.$type || subject.$type === "com.atproto.repo.strongRef"
				? subjectPath(ctx, subject?.uri, rkey)
				: null;
		}
		default:
			return null;
	}
};

export const resolveAtPath = async (ctx: BobbinContext, pathname: string) => {
	let uri: ParsedResourceUri;
	try {
		const raw = pathname.slice(1);
		// a raw did:web can contain its own %3a port separator
		const value = raw.startsWith("at:/") ? raw : decodeURIComponent(raw);
		uri = parseResourceUri(value.replace(/^at:\/(?!\/)/, "at://"));
	} catch {
		error(400, "Expected at:// followed by a handle or DID.");
	}
	return destination(ctx, uri).catch((cause) => {
		if (missing(httpStatusFor(cause))) return null;
		error(503, "Could not look up this AT URI. Try again in a moment.");
	});
};
