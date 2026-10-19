import { ClientResponseError, ok } from "@atcute/client";
import type { ResourceUri } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitDeletedRecord, awaitIndexedRecord } from "$lib/api/awaitRecord";
import { serviceClient } from "$lib/api/_request";
import { createBobbinClient } from "$lib/api/client";
import { createGrant, eraseGrant, updateCob, type CobRef } from "$lib/api/cob";
import { pingIndexNow } from "$lib/api/indexnow";
import { mainSchema as deleteRepoSchema } from "$lib/api/lexicons/types/org/tangled/repo/deleteRepo";
import type { Main as DeclarationRecord } from "$lib/api/lexicons/types/org/tangled/repo/declaration";
import type { RepoRecord } from "$lib/api/records";
import { knotFor } from "$lib/api/repo";
import { atUriOf, didOf, nsidOf, recordKeyOf } from "$lib/api/syntax";
import { createRecord, deleteRecord, readRecord } from "$lib/api/write";

const DECLARATION_COLLECTION = nsidOf("org.tangled.repo.declaration");
const COLLABORATOR_COLLECTION = nsidOf("org.tangled.graph.collaborator");

export interface ManifestEdit {
	description?: string;
	website?: string;
	topics?: readonly string[];
	spindle?: string;
	defaultBranch?: string;
}

const empty = (value: unknown): boolean =>
	value === undefined || value === "" || (Array.isArray(value) && value.length === 0);

// the knot refuses to clear the default branch once it's set, so an empty one keeps what's there
export const editedManifest = (manifest: RepoRecord, edit: ManifestEdit): RepoRecord =>
	Object.fromEntries(
		Object.entries({
			...manifest,
			...edit,
			defaultBranch: edit.defaultBranch || manifest.defaultBranch,
			$type: "org.tangled.repo.manifest"
		}).filter(([, value]) => !empty(value))
	) as RepoRecord;

export interface RepoHome {
	uri: string;
	knot: string;
}

const saveManifest = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoHome,
	mutate: (manifest: RepoRecord) => RepoRecord
): Promise<CobRef> => {
	const written = await updateCob<RepoRecord>(
		agent,
		knotFor(repo.knot),
		atUriOf(repo.uri),
		mutate
	);
	await awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), written);
	return written;
};

// the knot moves HEAD itself when the default branch changes
export const editManifest = (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoHome,
	edit: ManifestEdit
): Promise<CobRef> =>
	saveManifest(agent, bobbinUrl, repo, (manifest) => editedManifest(manifest, edit));

export interface RenamedRepo extends RepoHome {
	rkey: string;
}

// the declaration lives at the lowercased name, so it moves. new one up first, old one down last,
// so a rename that dies halfway never leaves the repo without a declaration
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
	if (await readRecord<DeclarationRecord>(agent, DECLARATION_COLLECTION, to)) {
		throw new Error(`A repository named "${name}" already exists in your account.`);
	}
	const current = await readRecord<DeclarationRecord>(agent, DECLARATION_COLLECTION, from);
	if (!current) throw new Error("This repository has no declaration in your account to move.");
	const moved = await createRecord(agent, DECLARATION_COLLECTION, current.value, to);
	try {
		await saveManifest(agent, bobbinUrl, repo, rename);
	} catch (cause) {
		await deleteRecord(agent, DECLARATION_COLLECTION, to, moved.cid).catch(() => {});
		throw cause;
	}
	await awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), moved);
	await deleteRecord(agent, DECLARATION_COLLECTION, from, current.written?.cid);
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
	rkey: string;
	knot: string;
	name: string;
	ownerDid: string;
	ownerHandle: string;
	repoDid?: string;
}

// the knot refuses to delete a repo while its declaration is still on the owner's pds, so that goes first
export const deleteRepo = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RepoLocation
): Promise<void> => {
	if (!repo.repoDid) throw new Error("This repository has no DID on its knot yet.");
	try {
		await deleteRecord(agent, DECLARATION_COLLECTION, recordKeyOf(repo.rkey));
	} catch (cause) {
		if (!isRecordGone(cause)) throw cause;
	}
	try {
		await ok(
			serviceClient(agent, repo.knot).xrpc.call(deleteRepoSchema, {
				input: { repo: didOf(repo.repoDid) }
			})
		);
	} catch (cause) {
		const detail = cause instanceof Error ? cause.message : String(cause);
		throw new Error(
			`The declaration is gone, but ${repo.knot} did not delete ${repo.name}: ${detail}`,
			{ cause }
		);
	}
	// bobbin keeps the manifest of a repo the knot dropped, but it lists repos by their declaration
	const declaration = `at://${repo.ownerDid}/${DECLARATION_COLLECTION}/${repo.rkey}`;
	const confirmed = await awaitDeletedRecord(
		createBobbinClient({ serviceUrl: bobbinUrl }),
		declaration as ResourceUri
	);
	if (!confirmed) {
		throw new Error("Deleted, but the appview has not caught up yet.");
	}
	pingIndexNow(`https://tangled.org/${repo.ownerHandle}/${repo.name}`);
};
