import type { CommentPage } from "#lib/components/comment/comments.ts";
import type { IssueData } from "#lib/components/repo/issues/IssueThreadView.svelte";
import type {
	EventPerson,
	TicketEvent,
	TicketEventChange
} from "#lib/components/repo/tickets/ticketEvents.ts";
import type { RepoInfo } from "#lib/components/repo/types.ts";

interface Placed {
	gap: number;
	at: number;
	actor: EventPerson;
	change: TicketEventChange;
}

const shaOf = (seed: string) => {
	let hash = 0x811c9dc5;
	for (const char of seed) hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193);
	return (hash >>> 0).toString(16).padStart(8, "0").slice(0, 7);
};

export const mockTicketEvents = (
	issue: IssueData,
	comments: CommentPage,
	labelNames: string[],
	repo: RepoInfo,
	now: Date = new Date()
): TicketEvent[] => {
	const anchors = [
		issue.createdAt,
		...comments.inputs
			.filter((input) => input.replyTo === null)
			.map((input) => input.comment.createdAt)
			.sort(),
		now.toISOString()
	].map((time) => new Date(time).getTime());
	const lastGap = anchors.length - 2;
	const gapAt = (gap: number) => Math.min(gap, lastGap);

	const author = { did: issue.authorDid, handle: issue.authorHandle };
	const owner = { did: repo.ownerDid, handle: repo.ownerHandle };
	const base = `/${repo.ownerHandle}/${repo.name}`;
	const sha = shaOf(issue.uri);

	const placed: Placed[] = [
		{
			gap: 0,
			at: 0.2,
			actor: author,
			change: {
				kind: "labeled",
				added: labelNames.length ? labelNames : ["bug"],
				removed: []
			}
		},
		{
			gap: 0,
			at: 0.4,
			actor: owner,
			change: {
				kind: "assigned",
				assignee: issue.assignees[0]?.did
					? { did: issue.assignees[0].did, handle: issue.assignees[0].handle }
					: owner
			}
		},
		{
			gap: gapAt(1),
			at: 0.5,
			actor: author,
			change: { kind: "renamed", from: `Draft: ${issue.title}`, to: issue.title }
		},
		{
			gap: gapAt(2),
			at: 0.6,
			actor: owner,
			change: {
				kind: "linked",
				pull: {
					number: "1",
					title: `fix: ${issue.title.toLowerCase()}`,
					href: `${base}/pulls`
				}
			}
		},
		{
			gap: lastGap,
			at: 0.4,
			actor: owner,
			change: { kind: "referenced", commit: { sha, href: `${base}/commit/${sha}` } }
		}
	];

	if (issue.state !== "open") {
		placed.push({ gap: lastGap, at: 0.8, actor: owner, change: { kind: issue.state } });
	} else if (lastGap >= 3) {
		placed.push(
			{ gap: 1, at: 0.8, actor: owner, change: { kind: "completed" } },
			{ gap: 2, at: 0.3, actor: author, change: { kind: "reopened" } }
		);
	}

	return placed.map(({ gap, at, actor, change }, index) => ({
		...change,
		id: `mock-${index}`,
		actor,
		createdAt: new Date(anchors[gap] + (anchors[gap + 1] - anchors[gap]) * at).toISOString()
	}));
};
