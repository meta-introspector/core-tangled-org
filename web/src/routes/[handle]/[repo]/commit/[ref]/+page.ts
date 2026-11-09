import { error } from "@sveltejs/kit";
import { browser } from "$app/env";
import { createBobbinClient } from "#lib/api/client.ts";
import { branches, knotMirrorTarget, requireGit, tags } from "#lib/api/gitclient.ts";
import {
	commitAtRef,
	emptyTreeOid,
	formatPatchUrl,
	mirrorChangeId,
	toMirrorCommitDetail
} from "#lib/api/knotmirror.ts";
import { getPatchStream } from "#lib/api/patchStream.ts";
import { errorMessage, settle, stream, toHttpError } from "#lib/api/load.ts";
import {
	cappedFetch,
	isDiffTooLarge,
	loadDiff,
	type RepoDiffDeps,
	type RepoDiffSpec
} from "#lib/api/repoDiff.ts";

import { refNamesByCommitHash, toBranchSummary, toTagSummary } from "#lib/api/repo.ts";
import { REF_LIMIT, withAuthorHandles } from "#lib/api/repoIndex.ts";
import type { Did } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo).then(requireGit);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const commitPromise = repoPromise.then(async (repo) => {
		if (!repo.repoDid) {
			error(503, "Repository is not available from the mirror");
		}
		const repoDid = repo.repoDid as Did;
		const wire = await commitAtRef(ctx, repoDid, event.params.ref).catch((cause) =>
			toHttpError(cause, "Could not load commit from the mirror")
		);
		if (!wire) error(404, "Commit not found");
		return { repoDid, wire };
	});
	// a commit that doesn't exist fails the load, so the error page takes over. streamed,
	// the 404 rejects inside the page mid-navigation and leaves the client router stuck
	// on the page it was leaving
	await commitPromise;

	const commitPage = commitPromise.then(async ({ repoDid, wire }) => {
		const parentRef = wire.parents[0];
		// the patch describes the same commit as the diff below, so it downloads
		// alongside it instead of after it. the component picks up whichever files
		// have already parsed by the time it mounts
		if (browser && parentRef) {
			getPatchStream(
				formatPatchUrl(parent.publicConfig.bobbinUrl, {
					repo: repoDid,
					from: parentRef,
					to: wire.oid
				})
			);
		}
		const spec: RepoDiffSpec = {
			kind: "diff",
			repo: repoDid,
			version: { base: parentRef ?? emptyTreeOid(wire.oid), head: wire.oid }
		};
		const git = knotMirrorTarget(parent.publicConfig, { repoDid }, event.fetch);
		// the ssr worker has a memory ceiling a multi-megabyte diff payload blows
		// through, so above the configured byte cap the body is abandoned mid-read
		// and the page refetches the diff from the browser instead
		const maxBytes = (await event.parent()).publicConfig.ssrDiffMaxBytes;
		const diffDeps: RepoDiffDeps = {
			ctx:
				!browser && maxBytes > 0
					? { ...git.ctx, fetch: cappedFetch(git.ctx.fetch, maxBytes) }
					: git.ctx,
			git
		};
		let diff;
		let diffSpec: RepoDiffSpec | undefined;
		let diffError: string | undefined;
		try {
			diff = await loadDiff(diffDeps, spec);
		} catch (cause) {
			if (isDiffTooLarge(cause)) diffSpec = spec;
			else diffError = errorMessage(cause, "Could not load commit diff from the mirror");
		}
		return {
			repoDid,
			commit: toMirrorCommitDetail(wire),
			parent: parentRef ?? "",
			changeId: mirrorChangeId(wire) ?? "",
			diff,
			diffSpec,
			diffError
		};
	});

	const authorPromise = commitPage.then(async ({ commit }) => {
		const [author] = await withAuthorHandles(
			[
				{
					hash: commit.hash,
					shortHash: commit.shortHash,
					subject: commit.subject,
					body: commit.body,
					authorName: commit.authorName,
					authorEmail: commit.authorEmail,
					authorDid: commit.authorDid,
					committerEmail: commit.committerEmail,
					signatureFingerprint: commit.signatureFingerprint,
					when: commit.authorWhen
				}
			],
			parent.publicConfig.bobbinUrl,
			event.fetch
		);
		return { did: author.authorDid, handle: author.authorHandle };
	});

	const refNamesPromise = commitPage.then(async ({ repoDid, commit }) => {
		const git = knotMirrorTarget(parent.publicConfig, { repoDid }, event.fetch);
		const [tagRes, branchRes] = await Promise.all([
			tags(git, REF_LIMIT).catch(() => ({ tags: [] })),
			branches(git, REF_LIMIT).catch(() => ({ branches: [] }))
		]);
		return (
			refNamesByCommitHash(
				[commit],
				(tagRes.tags ?? []).map(toTagSummary),
				(branchRes.branches ?? []).map((b) => toBranchSummary(b))
			)[commit.hash] ?? []
		);
	});

	return settle({
		ref: event.params.ref,
		commitPage: stream(commitPage),
		author: stream(authorPromise),
		refNames: stream(refNamesPromise),
		meta: {
			title: `Commit ${event.params.ref.slice(0, 8)} · ${event.params.repo} · Tangled`,
			description: `Commit ${event.params.ref.slice(0, 8)} in ${event.params.repo} on Tangled.`,
			type: "article" as const
		}
	});
};
