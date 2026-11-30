import { ClientResponseError } from "@atcute/client";
import { isDid, isHandle } from "@atcute/lexicons/syntax";
import type { BobbinContext } from "#lib/api/client.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import { atUriOf, type AtUri } from "#lib/api/syntax.ts";
import { getTickets } from "#lib/api/records.ts";
import { mentionKey, mentionLabel, type MarkdownMention } from "#lib/markup/mentions.ts";

export type { MarkdownMention } from "#lib/markup/mentions.ts";

export const resolveMarkdownMentions = async (
	ctx: BobbinContext | undefined,
	repo: string | undefined,
	text: string,
	existing: readonly MarkdownMention[] = []
): Promise<MarkdownMention[]> => {
	const { collectMentionLabels } = await import("#lib/markup/markdown.ts");
	const labels = new Map(collectMentionLabels(text).map((label) => [mentionKey(label), label]));
	const known = new Map(existing.map((mention) => [mentionLabel(mention), mention]));
	const records = new Map<string, { uri: AtUri; kind?: string }>();
	for (const [label, written] of labels) {
		if (known.has(label) || !ctx) continue;
		if (label.startsWith("@")) {
			const handle = written.slice(1);
			if (!isHandle(handle)) continue;
			try {
				const { did } = await resolveMiniDoc(ctx, handle.toLowerCase());
				if (isDid(did))
					known.set(label, {
						$type: "org.tangled.markup.markdown#mentionUser",
						handle,
						did
					});
			} catch (error) {
				if (!(error instanceof ClientResponseError) || ![400, 404].includes(error.status))
					throw error;
			}
		} else if (repo && isDid(repo)) {
			// shortcut: resolve local ticket labels only; add cross-repo conventions when needed
			const match = /^#(?:(issue|pull)\/)?([A-Za-z0-9._~:-]+)$/.exec(label);
			if (match && match[2].length <= 512)
				records.set(label, {
					uri: atUriOf(`at://${repo}/org.tangled.track.ticket/${match[2]}`),
					kind: match[1]
				});
		}
	}
	if (ctx && records.size) {
		const { items } = await getTickets(ctx, [
			...new Set([...records.values()].map(({ uri }) => uri))
		]);
		const byUri = new Map(items.map((item) => [item.uri, item]));
		for (const [label, { uri, kind }] of records) {
			const item = byUri.get(uri);
			if (
				!item?.cid ||
				(kind && (kind === "pull") !== (item.value.targetBranch !== undefined))
			)
				continue;
			known.set(label, {
				$type: "org.tangled.markup.markdown#mentionRecord",
				label: label.slice(1),
				record: { uri, cid: item.cid }
			});
		}
	}
	return [...labels.keys()].flatMap((label) => {
		const bound = known.get(label);
		return bound ? [bound] : [];
	});
};
