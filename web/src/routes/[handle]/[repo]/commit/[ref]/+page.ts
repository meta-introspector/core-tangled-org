import { error } from "@sveltejs/kit";
import { browser } from "$app/environment";
import { ClientResponseError, createBobbinClient } from "$lib/api/client";
import { diffFor } from "$lib/api/diff";
import type { DiffFile } from "$lib/api/diff";
import { stream, toHttpError } from "$lib/api/load";
import { toCommitDetail } from "$lib/api/repo";
import { withAuthorHandles } from "$lib/api/repoIndex";
import { diffRowKey, toFileDiffMetadata } from "$lib/components/repo/fileDiff";
import { pierreDiffOptions } from "$lib/components/repo/pierre";
import type { DiffStyle } from "$lib/components/repo/pierre";
import type { PageLoad } from "./$types";

const prerenderDiffs = async (
	files: DiffFile[],
	style: DiffStyle
): Promise<Record<string, string> | undefined> => {
	if (browser) return undefined;
	const { preloadFileDiff } = await import("@pierre/diffs/ssr");
	const options = pierreDiffOptions(style);
	const entries = await Promise.all(
		files
			.filter((file) => !file.is_binary)
			.map(async (file) => {
				const { prerenderedHTML } = await preloadFileDiff({
					fileDiff: toFileDiffMetadata(file),
					options
				});
				return [diffRowKey(file), prerenderedHTML] as const;
			})
	);
	return Object.fromEntries(entries);
};

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repoPromise = Promise.resolve(parent.repo);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const diffPromise = repoPromise.then(async (repo) => {
		const result = await diffFor(ctx, repo.uri, event.params.ref).catch(
			(cause: unknown): never => {
				if (cause instanceof ClientResponseError && cause.status === 404) {
					error(404, "Commit not found");
				}
				return toHttpError(cause, "Could not load commit");
			}
		);
		if (!result?.diff?.commit) error(404, "Commit not found");
		return result.diff;
	});

	// resolve the author against the email-did mapping so the header can show
	// the account; null when the commit is absent (the 404 guard already ran)
	const authorPromise = diffPromise.then(async (diff) => {
		const c = diff.commit;
		if (!c) return null;
		const detail = toCommitDetail(c);
		const [author] = await withAuthorHandles(
			[
				{
					hash: detail.hash,
					shortHash: detail.shortHash,
					subject: detail.subject,
					body: detail.body,
					authorName: detail.authorName,
					authorEmail: detail.authorEmail,
					authorDid: detail.authorDid,
					when: detail.authorWhen
				}
			],
			parent.publicConfig.bobbinUrl,
			event.fetch
		);
		return { did: author.authorDid, handle: author.authorHandle };
	});

	const style = event.url.searchParams.get("diff") === "split" ? "split" : "unified";
	const prerendered = diffPromise.then((diff) => prerenderDiffs(diff.diff ?? [], style));

	return {
		ref: event.params.ref,
		commitDiff: stream(diffPromise),
		author: stream(authorPromise),
		prerendered: stream(prerendered)
	};
};
