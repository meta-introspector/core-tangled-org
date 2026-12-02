import { ClientResponseError, ok } from "@atcute/client";
import type { ResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitDeletedRecord, awaitIndexedRecord } from "#lib/api/awaitRecord.ts";
import { clear } from "#lib/api/cache.ts";
import { DECLARATION_COLLECTION, declarationsIn, nameTaken } from "#lib/api/declaration.ts";
import { serviceClient, spindleHostFor } from "#lib/api/_request.ts";
import {
	createAuthenticatedBobbinClient,
	createBobbinClient,
	viewerCredentials
} from "#lib/api/client.ts";
import { getBrowserAuth } from "#lib/auth.svelte.ts";
import { MissingGrant } from "#lib/auth/agent.ts";
import { createGrant, eraseGrant, knotProcedure, updateCob, type CobRef } from "#lib/api/cob.ts";
import { pingIndexNow } from "#lib/api/indexnow.ts";
import { mainSchema as deleteRepoSchema } from "#lib/api/lexicons/types/org/tangled/repo/deleteRepo.ts";
import type { $output as SetDefaultBranchOutput } from "#lib/api/lexicons/types/org/tangled/git/setDefaultBranch.ts";
import { getRepoByRepoDid, type RepoRecord } from "#lib/api/records.ts";
import { cobTarget, knotFor } from "#lib/api/repo.ts";
import { atUriOf, didOf, nsidOf, recordKeyOf } from "#lib/api/syntax.ts";
import { deleteRecord } from "#lib/api/write.ts";
import { pollUntil } from "#lib/sleep.ts";

const COLLABORATOR_COLLECTION = nsidOf("org.tangled.graph.collaborator");
const SET_DEFAULT_BRANCH_NSID = nsidOf("org.tangled.git.setDefaultBranch");
const PRIVATE_DELETE_WAIT_MS = 30_000;

export interface ManifestEdit {
	description?: string;
	website?: string;
	topics?: readonly string[];
	spindle?: string;
}

const empty = (value: unknown): boolean =>
	value === undefined || value === "" || (Array.isArray(value) && value.length === 0);

// older manifests still carry defaultBranch, which the knot now refuses
export const editedManifest = (manifest: RepoRecord, edit: ManifestEdit): RepoRecord =>
	Object.fromEntries(
		Object.entries({
			...manifest,
			...edit,
			$type: "org.tangled.repo.manifest"
		}).filter(([key, value]) => key !== "defaultBranch" && !empty(value))
	) as RepoRecord;

export interface RepoHome {
	uri: string;
	knot: string;
	private: boolean;
}

const updateManifest = (
	agent: OAuthUserAgent,
	repo: RepoHome,
	mutate: (manifest: RepoRecord) => RepoRecord
): Promise<CobRef> => updateCob<RepoRecord>(agent, cobTarget(repo), atUriOf(repo.uri), mutate);

const awaitManifest = (bobbinUrl: string, written: CobRef): Promise<void> =>
	awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), written);

const saveManifest = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoHome,
	mutate: (manifest: RepoRecord) => RepoRecord
): Promise<CobRef> => {
	const written = await updateManifest(agent, repo, mutate);
	await awaitManifest(bobbinUrl, written);
	return written;
};

export const editManifest = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoHome,
	edit: ManifestEdit
): Promise<CobRef> => {
	if (edit.spindle) spindleHostFor(edit.spindle);
	return saveManifest(agent, bobbinUrl, repo, (manifest) => editedManifest(manifest, edit));
};

export interface RenamedRepo extends RepoHome {
	rkey: string;
}

// new declaration up first and old one down last, so a rename that dies halfway still has one
export const renameRepo = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RenamedRepo,
	name: string
): Promise<void> => {
	const from = recordKeyOf(repo.rkey);
	const to = recordKeyOf(name.toLowerCase());
	const rename = (manifest: RepoRecord): RepoRecord => ({
		...manifest,
		declaration: { ...manifest.declaration, name }
	});
	if (from === to) {
		await saveManifest(agent, bobbinUrl, repo, rename);
		return;
	}
	const pocket = createAuthenticatedBobbinClient(
		{ bobbinUrl, pocketServiceDid: getBrowserAuth()?.pocketServiceDid },
		agent
	);
	if (await nameTaken(agent, pocket, to, repo.private)) {
		throw new Error(`A repository named "${name}" already exists in your account.`);
	}
	const declarations = declarationsIn(agent, bobbinUrl, repo.private);
	const current = await declarations.read(from);
	if (!current) throw new Error("This repository has no declaration in your account to move.");
	const moved = await declarations.add(to, current.value);
	// undo the move only if updateManifest fails, not when waiting on bobbin does
	const renamed = await updateManifest(agent, repo, rename).catch(async (cause: unknown) => {
		await moved.undo().catch(() => {});
		throw cause;
	});
	await awaitManifest(bobbinUrl, renamed);
	await moved.indexed();
	await declarations.remove(from, current.cid);
};

export const setDefaultBranch = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	knot: string,
	repoDid: string,
	branch: string
): Promise<void> => {
	const refs = await knotProcedure<SetDefaultBranchOutput>(
		agent,
		knotFor(knot),
		didOf(repoDid),
		SET_DEFAULT_BRANCH_NSID,
		{ branch }
	);
	await awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), refs);
};

export const addCollaborator = (
	agent: OAuthUserAgent,
	knot: string,
	repoDid: string,
	subject: string
): Promise<void> =>
	createGrant(agent, knotFor(knot), didOf(repoDid), COLLABORATOR_COLLECTION, didOf(subject));

export const removeCollaborator = (
	agent: OAuthUserAgent,
	knot: string,
	repoDid: string,
	subject: string
): Promise<void> =>
	eraseGrant(agent, knotFor(knot), didOf(repoDid), COLLABORATOR_COLLECTION, didOf(subject));

const isRecordGone = (cause: unknown): boolean =>
	cause instanceof ClientResponseError &&
	(cause.status === 404 || cause.error === "RecordNotFound");

export interface RepoLocation {
	private?: boolean;
	rkey: string;
	knot: string;
	name: string;
	ownerDid: string;
	ownerHandle: string;
	repoDid?: string;
}

// the knot returns 409 while the pds declaration exists, so that goes first
export const deleteRepo = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoLocation
): Promise<void> => {
	const { repoDid } = repo;
	if (!repoDid) throw new Error("This repository has no DID on its knot yet.");
	const rkey = recordKeyOf(repo.rkey);
	if (!repo.private) {
		try {
			await deleteRecord(agent, DECLARATION_COLLECTION, rkey);
		} catch (cause) {
			if (!isRecordGone(cause)) throw cause;
		}
	}
	try {
		await ok(
			serviceClient(agent, repo.knot).xrpc.call(deleteRepoSchema, {
				input: { repo: didOf(repoDid) }
			})
		);
	} catch (cause) {
		const detail = cause instanceof Error ? cause.message : String(cause);
		const lead = repo.private ? "" : "The declaration is gone, but ";
		throw new Error(`${lead}${repo.knot} did not delete ${repo.name}: ${detail}`, { cause });
	}
	const pocket = declarationsIn(agent, bobbinUrl, true);
	try {
		if ((await pocket.read(rkey))?.value.repo === repoDid) await pocket.remove(rkey);
	} catch (cause) {
		if (repo.private || !(cause instanceof MissingGrant)) {
			const detail = cause instanceof Error ? cause.message : String(cause);
			throw new Error(
				`${repo.name} is deleted, but its name may still be reserved: ${detail}`,
				{
					cause
				}
			);
		}
	}
	const bobbin = createBobbinClient({ serviceUrl: bobbinUrl });
	if (repo.private && viewerCredentials(bobbinUrl)) {
		const signal = AbortSignal.timeout(PRIVATE_DELETE_WAIT_MS);
		await pollUntil(
			() => getRepoByRepoDid(bobbin, repoDid, { signal }).then(() => false, isRecordGone),
			PRIVATE_DELETE_WAIT_MS
		);
	}
	clear();
	if (repo.private) return;
	// bobbin keeps the manifest of a repo the knot dropped, but it lists repos by their declaration
	const declaration = `at://${repo.ownerDid}/${DECLARATION_COLLECTION}/${repo.rkey}`;
	const confirmed = await awaitDeletedRecord(bobbin, declaration as ResourceUri);
	if (!confirmed) {
		throw new Error("Deleted, but the appview has not caught up yet.");
	}
	pingIndexNow(`https://tangled.org/${repo.ownerHandle}/${repo.name}`);
};
