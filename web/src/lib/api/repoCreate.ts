import { ClientResponseError, ok } from "@atcute/client";
import type { Datetime, Did } from "@atcute/lexicons/syntax";
import { didOf, knotOf, nsidOf, recordKeyOf } from "#lib/api/syntax.ts";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitIndexedRecord } from "#lib/api/awaitRecord.ts";
import { hostForKnot, serviceUrlFor, spindleHostFor, tryHostForKnot } from "#lib/api/_request.ts";
import {
	createAuthenticatedBobbinClient,
	createBobbinClient,
	type BobbinContext
} from "#lib/api/client.ts";
import { getBrowserAuth } from "#lib/auth.svelte.ts";
import { branches } from "#lib/api/knotmirror.ts";
import { mintLink } from "#lib/api/knotLink.ts";
import { declareRepo } from "#lib/api/pipelineActions.ts";
import {
	mainSchema as createRepoSchema,
	type $input as CreateRepoKnotInput
} from "#lib/api/lexicons/types/org/tangled/repo/createRepo.ts";
import type { Main as DeclarationRecord } from "#lib/api/lexicons/types/org/tangled/repo/declaration.ts";
import { mainSchema as deleteRepoSchema } from "#lib/api/lexicons/types/org/tangled/repo/deleteRepo.ts";
import { createRecord, deleteRecord, type WrittenRecord } from "#lib/api/write.ts";
import { pingIndexNow } from "#lib/api/indexnow.ts";
import { leaseOnce } from "#lib/api/leases.ts";
import { DECLARATION_COLLECTION, nameTaken } from "#lib/api/declaration.ts";
import { deletePocketRecord, putPocketRecord } from "#lib/api/pocket.ts";
import { getRepoByRepoDid } from "#lib/api/records.ts";
import { sleep } from "#lib/sleep.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";

const MIRROR_BUDGET_MS = 30_000;
// bobbin backs off 60s when it checks pocket before putPocketRecord lands
const PRIVATE_VISIBILITY_BUDGET_MS = 75_000;
const MIRROR_FIRST_POLL_MS = 250;
const MIRROR_LAST_POLL_MS = 2_000;
const UPLOAD_PACK = nsidOf("org.tangled.git.uploadPack");

export interface RepoCreationInput {
	ownerDid: Did;
	ownerHandle: string;
	name: string;
	description?: string;
	defaultBranch?: string;
	knot: string;
	spindle?: string;
	forkOf?: {
		did: Did;
		privateSource?: { knot: string; agent: () => Promise<OAuthUserAgent> };
	};
	private?: boolean;
	retryImport?: boolean;
}

export interface CreatedRepo {
	ownerHandle: string;
	name: string;
	repoDid: Did;
	spindleError?: string;
}

export const validateRepoName = (rawName: string): string => {
	if (rawName.length === 0) throw new Error("Enter a repository name.");
	if (rawName.length > 100)
		throw new Error("Use 100 characters or fewer for the repository name.");
	if (rawName.includes("/") || rawName.includes("\\")) {
		throw new Error("Remove the slashes from the repository name.");
	}
	if (rawName.startsWith(".") || rawName.endsWith(".")) {
		throw new Error(
			"Start and end the repository name with a letter, number, hyphen, or underscore."
		);
	}
	if (!/^[a-zA-Z0-9._-]+$/.test(rawName)) {
		throw new Error(
			"Use only letters, numbers, periods, hyphens, and underscores in the repository name."
		);
	}
	if (rawName.includes(".."))
		throw new Error("Use single periods in the repository name, not two or more in a row.");
	if (rawName.toLowerCase() === "self")
		throw new Error(
			`${JSON.stringify(rawName)} is reserved. Choose a different repository name.`
		);

	return /\.git$/i.test(rawName) ? rawName.slice(0, -4) : rawName;
};

export const BRANCH_NAME_MAX_BYTES = 244;

export const branchNameProblem = (branch: string): string | undefined => {
	if (branch.length === 0) return "Enter a default branch.";
	if (new TextEncoder().encode(branch).length > BRANCH_NAME_MAX_BYTES) {
		return `Use a shorter branch name, up to ${BRANCH_NAME_MAX_BYTES} bytes.`;
	}
	const control = [...branch].some((char) => char.charCodeAt(0) <= 0x20 || char === "\x7f");
	if (control || /[~^:?*[\\]/.test(branch)) {
		return "Use a branch name without spaces or any of these characters: ~ ^ : ? * [ \\";
	}
	if (branch === "@" || branch.includes("@{"))
		return "Use a branch name other than @, without @{.";
	if (branch.startsWith("-")) return "Start the branch name with a letter or number.";
	if (branch.includes("..")) return "Use single periods in the branch name, not two in a row.";
	if (branch.startsWith("/") || branch.endsWith("/") || branch.includes("//")) {
		return "Separate branch name parts with single slashes, without a slash at the start or end.";
	}
	if (branch.endsWith(".")) return "End the branch name with a letter or number.";
	if (branch.split("/").some((part) => part.startsWith(".") || part.endsWith(".lock"))) {
		return "Start each part of the branch name without a period, and don't end it in .lock.";
	}
	return undefined;
};

const messageOf = (cause: unknown): string =>
	cause instanceof Error ? cause.message : String(cause);

// without needBranches this only says the mirror knows the repo, it answers 404 until it does
const isMirrored = async (mirror: BobbinContext, repo: Did, needBranches: boolean) => {
	try {
		const { branches: found } = await branches(mirror, { repo, limit: 1 });
		return !needBranches || found.length > 0;
	} catch {
		return false;
	}
};

// the page reads git through the mirror, so redirecting before it has the repo lands on an error.
// giving up isn't a failure, the page has its own not-synced state
const awaitMirrored = async (bobbinUrl: string, repoDid: Did, forkOf?: Did): Promise<void> => {
	const mirror = createBobbinClient({ serviceUrl: bobbinUrl });
	// the mirror knows a fork before the upstream's commits reach it, and that page reads as empty
	const needBranches = forkOf ? await isMirrored(mirror, forkOf, true) : false;
	await pollUntil(() => isMirrored(mirror, repoDid, needBranches));
};

export const awaitRepoShown = (bobbinUrl: string, repoDid: Did): Promise<void> => {
	const bobbin = createBobbinClient({ serviceUrl: bobbinUrl });
	return pollUntil(
		() =>
			getRepoByRepoDid(bobbin, repoDid).then(
				() => true,
				() => false
			),
		PRIVATE_VISIBILITY_BUDGET_MS
	);
};

const pollUntil = async (
	ready: () => Promise<boolean>,
	budgetMs = MIRROR_BUDGET_MS
): Promise<void> => {
	const deadline = Date.now() + budgetMs;
	let delay = MIRROR_FIRST_POLL_MS;
	while (!(await ready()) && Date.now() + delay < deadline) {
		await sleep(delay);
		delay = Math.min(delay * 2, MIRROR_LAST_POLL_MS);
	}
};

const revertDeclaration = async (remove: () => Promise<unknown>): Promise<string | null> => {
	try {
		await remove();
		return null;
	} catch (cause) {
		return `the repository declaration could not be reverted: ${messageOf(cause)}`;
	}
};

const deleteKnotRepo = async (
	agent: OAuthUserAgent,
	input: RepoCreationInput,
	repoDid: Did
): Promise<string | null> => {
	const knotHost = hostForKnot(input.knot);
	const ctx = createBobbinClient({
		serviceUrl: serviceUrlFor(knotHost),
		agent
	});
	let lastError = "unknown error";
	for (const delay of [0, 2_000, 5_000]) {
		if (delay > 0) await sleep(delay);
		try {
			await ok(ctx.xrpc.call(deleteRepoSchema, { input: { repo: repoDid } }));
			return null;
		} catch (cause) {
			lastError = messageOf(cause);
		}
	}
	return `the repository on ${knotHost} could not be reverted: ${lastError}`;
};

const forkKnotHost = (knot: string) => {
	const host = tryHostForKnot(knot);
	return host ? URL.parse(serviceUrlFor(host))?.host : undefined;
};

export const isCrossKnotFork = (source: string, target: string): boolean => {
	const from = forkKnotHost(source);
	const to = forkKnotHost(target);
	return !!from && !!to && from !== to;
};

export const createRepo = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	input: RepoCreationInput
): Promise<CreatedRepo> => {
	const name = validateRepoName(input.name);
	const rkey = recordKeyOf(name.toLowerCase());
	const description = input.description?.trim() || undefined;
	const spindleAddress = input.spindle?.trim();
	const spindle = spindleAddress ? spindleHostFor(spindleAddress) : undefined;
	if ([...(description ?? "")].length > 140) {
		throw new Error("Description must be 140 characters or fewer.");
	}
	if (input.defaultBranch !== undefined) {
		const problem = branchNameProblem(input.defaultBranch);
		if (problem) throw new Error(problem);
	}
	if (!input.knot) throw new Error("Select a knot.");
	if (agent.sub !== input.ownerDid) throw new Error("The active account changed. Try again.");

	const knotHost = hostForKnot(input.knot);
	const fork = input.forkOf;
	const privateSource = fork?.privateSource;
	const sourceHost = privateSource && forkKnotHost(privateSource.knot);
	if (privateSource && !sourceHost) throw new Error("The source repository has no valid knot.");
	const crossKnot = !!sourceHost && sourceHost !== forkKnotHost(knotHost);
	const makePrivate = Boolean(input.private || privateSource);
	if (input.retryImport && !crossKnot)
		throw new Error("Only private forks on another knot can be retried here.");

	const pocket = createAuthenticatedBobbinClient(
		{ bobbinUrl, pocketServiceDid: getBrowserAuth()?.pocketServiceDid },
		agent
	);
	if (!input.retryImport && (await nameTaken(agent, pocket, rkey, makePrivate)))
		throw new Error(
			`A repository named "${name}" already exists in your account. Choose another name.`
		);

	const createdAt = new Date().toISOString() as Datetime;
	const knot = createBobbinClient({ serviceUrl: serviceUrlFor(knotHost), agent });
	let source: CreateRepoKnotInput["source"];
	if (fork && privateSource && sourceHost && crossKnot) {
		try {
			const link = await mintLink(
				await privateSource.agent(),
				knotOf(sourceHost),
				didOf(fork.did),
				UPLOAD_PACK,
				{}
			);
			source = { $type: "org.tangled.repo.createRepo#sourceLink", uri: link.url };
		} catch {
			throw new Error(`Could not get read access from ${sourceHost}.`);
		}
	} else if (fork) {
		source = { $type: "org.tangled.repo.defs#sourceTangled", did: fork.did };
	}
	const created = await ok(
		knot.xrpc.call(createRepoSchema, {
			input: {
				name: recordKeyOf(name),
				createdAt,
				...(input.defaultBranch ? { defaultBranch: input.defaultBranch } : {}),
				...(description ? { description } : {}),
				...(spindle ? { spindle: serviceDidForHost(spindle) as Did } : {}),
				...(makePrivate ? { private: true } : {}),
				...(input.retryImport ? { retryImport: true } : {}),
				...(source ? { source } : {})
			}
		})
	).catch((cause: unknown) => {
		if (crossKnot)
			throw new Error(
				input.retryImport
					? `${knotHost} could not retry the import. Check that the failed fork uses this name and knot.`
					: `${knotHost} could not start the private fork.`
			);
		if (cause instanceof ClientResponseError && cause.error === "InvalidRequest") {
			throw new Error(
				`${knotHost} rejected the repository settings. Check the name and default branch.`,
				{ cause }
			);
		}
		throw cause;
	});
	const repoDid = created.did;
	if (!repoDid) {
		throw new Error("Knot failed to mint a repo DID. The knot may need to be upgraded.");
	}

	if (!input.retryImport) {
		let written: WrittenRecord | undefined;
		try {
			const declaration: DeclarationRecord = {
				$type: "org.tangled.repo.declaration",
				repo: repoDid,
				createdAt
			};
			if (makePrivate) {
				await putPocketRecord(pocket, DECLARATION_COLLECTION, rkey, declaration);
			} else {
				written = await createRecord(agent, DECLARATION_COLLECTION, declaration, rkey);
				await awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), written);
			}
		} catch (cause) {
			const writtenCid = written?.cid;
			const recordRollback = writtenCid
				? await revertDeclaration(() =>
						deleteRecord(agent, DECLARATION_COLLECTION, rkey, writtenCid)
					)
				: null;
			// a failed putPocketRecord can still land and hold the name
			const pocketRollback = makePrivate
				? await revertDeclaration(() =>
						deletePocketRecord(pocket, DECLARATION_COLLECTION, rkey)
					)
				: null;
			const knotRollback = recordRollback
				? null
				: await deleteKnotRepo(agent, input, repoDid);
			const rollback = [recordRollback, pocketRollback, knotRollback]
				.filter(Boolean)
				.join("; ");
			throw new Error(
				`Failed to create repository: ${messageOf(cause)}${rollback ? `. Also, ${rollback}.` : ""}`,
				{ cause }
			);
		}
	}

	let spindleError: string | undefined;
	if (makePrivate) {
		await leaseOnce(agent, { repoDid, knot: input.knot });
		if (!input.retryImport && spindle) {
			try {
				await declareRepo(agent, new URL(serviceUrlFor(spindle)), didOf(repoDid));
			} catch (cause) {
				spindleError = messageOf(cause);
			}
		}
	} else {
		await awaitMirrored(bobbinUrl, repoDid, fork?.did);
		pingIndexNow(`https://tangled.org/${input.ownerHandle}/${name}`);
	}

	return {
		ownerHandle: input.ownerHandle,
		name,
		repoDid,
		...(spindleError !== undefined ? { spindleError } : {})
	};
};
