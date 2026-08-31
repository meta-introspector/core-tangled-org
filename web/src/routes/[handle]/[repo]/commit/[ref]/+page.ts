import { error } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { knotMirrorTarget } from "$lib/api/gitclient";
import { commitAtRef, mirrorChangeId, toMirrorCommitDetail } from "$lib/api/gitmirror";
import { stream, toHttpError } from "$lib/api/load";
import { loadDiff } from "$lib/api/pullDiff";
import { withAuthorHandles } from "$lib/api/repoIndex";
import type { Did } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const commitPage = repoPromise.then(async (repo) => {
		if (!repo.repoDid || !parent.publicConfig.knotMirrorUrl) {
			error(503, "Repository is not available from the mirror");
		}
		const repoDid = repo.repoDid as Did;
		const wire = await commitAtRef(ctx, repoDid, event.params.ref).catch((cause) =>
			toHttpError(cause, "Could not load commit from the mirror")
		);
		if (!wire) error(404, "Commit not found");
		const parentRef = wire.parents[0];
		const diff = parentRef
			? await loadDiff(
					{
						ctx,
						git: knotMirrorTarget(parent.publicConfig, { repoDid }, event.fetch)
					},
					{
						kind: "diff",
						repo: repoDid,
						version: { base: parentRef, head: wire.oid }
					}
				).catch((cause) => toHttpError(cause, "Could not load commit diff from the mirror"))
			: undefined;
		return {
			repoDid,
			commit: toMirrorCommitDetail(wire),
			parent: parentRef ?? "",
			changeId: mirrorChangeId(wire) ?? "",
			diff,
			diffError: parentRef ? undefined : "Root commit diffs are not supported by the mirror."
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
					when: commit.authorWhen
				}
			],
			parent.publicConfig.bobbinUrl,
			event.fetch
		);
		return { did: author.authorDid, handle: author.authorHandle };
	});

	return {
		ref: event.params.ref,
		commitPage: stream(commitPage),
		author: stream(authorPromise)
	};
};
