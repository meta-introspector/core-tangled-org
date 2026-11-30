import { ClientResponseError } from "@atcute/client";
import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitIndexedRecord } from "#lib/api/awaitRecord.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { readCob, updateCob, type CobRecord } from "#lib/api/cob.ts";
import { DECLARATION_COLLECTION, declarationsIn } from "#lib/api/declaration.ts";
import type { RepoRecord } from "#lib/api/records.ts";
import { cobTarget, fetchRepoByName, knotFor } from "#lib/api/repo.ts";
import { editedManifest, type RenamedRepo } from "#lib/api/repoSettings.ts";
import { atUriOf, recordKeyOf, type Rkey } from "#lib/api/syntax.ts";
import { didFromUri } from "#lib/api/uri.ts";
import { knotOfRepoDid } from "#lib/auth.svelte.ts";
import { pollUntil } from "#lib/sleep.ts";

const PUBLIC_ROUTE_BUDGET_MS = 30_000;

const matches = (agent: OAuthUserAgent, rkey: Rkey, manifest: RepoRecord) =>
	manifest.declaration.owner === agent.sub && manifest.declaration.name.toLowerCase() === rkey;

const checkName = (claimedDid: Did | undefined, repoDid: Did) => {
	if (claimedDid && claimedDid !== repoDid) {
		throw new Error("A public repository with this name already exists in your account.");
	}
};

const finishPublication = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	rkey: Rkey,
	manifest: CobRecord<RepoRecord>
) => {
	const did = didFromUri(manifest.uri);
	const pocket = declarationsIn(agent, bobbinUrl, true);
	const pds = declarationsIn(agent, bobbinUrl, false);
	try {
		const claim = await pds.read(rkey);
		checkName(claim?.value.repo, did);
		if (!claim) {
			const pending = await pocket.read(rkey);
			if (pending?.value.repo !== did) {
				throw new Error("This repository's name is no longer reserved for it.");
			}
			await pds.add(rkey, {
				$type: "org.tangled.repo.declaration",
				repo: did,
				createdAt: pending.value.createdAt
			});
		}
		const bobbin = createBobbinClient({
			serviceUrl: bobbinUrl,
			fetch: (input, init) =>
				fetch(input, { ...init, credentials: "omit", cache: "no-store" })
		});
		await Promise.all([
			awaitIndexedRecord(bobbin, { uri: manifest.uri }),
			awaitIndexedRecord(bobbin, {
				uri: atUriOf(`at://${agent.sub}/${DECLARATION_COLLECTION}/${rkey}`)
			})
		]);
		const signal = AbortSignal.timeout(PUBLIC_ROUTE_BUDGET_MS);
		const routed = await pollUntil(async () => {
			const view = await fetchRepoByName(bobbin, agent.sub, rkey, { signal }).catch(
				(cause: unknown) => {
					if (signal.aborted) return null;
					throw cause;
				}
			);
			return (
				view?.uri === manifest.uri &&
				view.value.visibility === "public" &&
				matches(agent, rkey, view.value)
			);
		}, PUBLIC_ROUTE_BUDGET_MS);
		if (!routed) throw new Error("try again in a moment");
	} catch (cause) {
		const detail = cause instanceof Error ? cause.message : String(cause);
		throw new Error(
			`This repository is already public. Its public listing isn't ready: ${detail}`,
			{ cause }
		);
	}
	try {
		if ((await pocket.read(rkey))?.value.repo === did) await pocket.remove(rkey);
	} catch (cause) {
		throw new Error(
			"This repository is already public and listed. Retry to remove the old private declaration.",
			{ cause }
		);
	}
};

export const publishRepo = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RenamedRepo
): Promise<void> => {
	const rkey = recordKeyOf(repo.rkey);
	const uri = atUriOf(repo.uri);
	const did = didFromUri(uri);
	const claim = await declarationsIn(agent, bobbinUrl, false).read(rkey);
	checkName(claim?.value.repo, did);
	if (!claim && (await declarationsIn(agent, bobbinUrl, true).read(rkey))?.value.repo !== did) {
		throw new Error("This repository's name is no longer reserved for it.");
	}
	rememberRepoPublication(agent.sub, rkey);
	let manifest;
	try {
		manifest = await updateCob<RepoRecord>(agent, cobTarget(repo), uri, (current) => {
			if (!matches(agent, rkey, current)) {
				throw new Error(
					"The repository's owner or name changed. Check its settings and try again."
				);
			}
			return { ...editedManifest(current, {}), visibility: "public" };
		});
	} catch (cause) {
		const detail = cause instanceof Error ? cause.message : String(cause);
		throw new Error(
			`The knot didn't confirm whether this repository is public. Retry to check: ${detail}`,
			{ cause }
		);
	}
	await finishPublication(agent, bobbinUrl, rkey, manifest);
	forgetRepoPublication(agent.sub, rkey);
};

export const findRepoPublication = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	name: string
): Promise<CobRecord<RepoRecord> | null> => {
	const rkey = recordKeyOf(name.toLowerCase());
	const pending = await declarationsIn(agent, bobbinUrl, true).read(rkey);
	if (!pending) {
		forgetRepoPublication(agent.sub, rkey);
		return null;
	}
	const did = pending.value.repo;
	const knot = knotFor(await knotOfRepoDid(did));
	const uri = atUriOf(`at://${did}/org.tangled.repo.manifest/self`);
	// no auth, the owner's read can show a public manifest before the knot flips its registry
	const manifest = await readCob<RepoRecord>(knot, uri).catch((cause: unknown) => {
		if (cause instanceof ClientResponseError && cause.error === "RepoNotFound") return null;
		throw cause;
	});
	return manifest?.uri === uri &&
		manifest.value.visibility === "public" &&
		matches(agent, rkey, manifest.value)
		? manifest
		: null;
};

export const resumeRepoPublication = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	name: string,
	expectedUri?: string
): Promise<void> => {
	const manifest = await findRepoPublication(agent, bobbinUrl, name);
	if (!manifest || (expectedUri && manifest.uri !== expectedUri)) {
		throw new Error(
			"Couldn't find this repository's pending public listing. Reload to check its visibility."
		);
	}
	const rkey = recordKeyOf(name.toLowerCase());
	await finishPublication(agent, bobbinUrl, rkey, manifest);
	forgetRepoPublication(agent.sub, rkey);
};

const pendingPrefix = (owner: Did) => `tangled:pending-publish:${owner}:`;

export const pendingRepoPublications = (owner: Did): string[] => {
	const prefix = pendingPrefix(owner);
	try {
		return Object.keys(localStorage)
			.filter((key) => key.startsWith(prefix))
			.map((key) => key.slice(prefix.length));
	} catch {
		return [];
	}
};

// losing localStorage only drops the list, opening the repo by name still finds it
const rememberRepoPublication = (owner: Did, rkey: string) => {
	try {
		localStorage.setItem(`${pendingPrefix(owner)}${rkey}`, "1");
	} catch {
		return;
	}
};

const forgetRepoPublication = (owner: Did, rkey: string) => {
	try {
		localStorage.removeItem(`${pendingPrefix(owner)}${rkey}`);
	} catch {
		return;
	}
};
