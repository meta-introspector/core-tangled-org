import { isRecordKey } from "@atcute/lexicons/syntax";

export interface TicketRefTarget {
	owner: string;
	repo: string;
	rkey: string;
	isPull: boolean;
}

const KINDS: Record<string, boolean> = { issues: false, pulls: true };

export const parseTicketUrl = (href: string, host: string): TicketRefTarget | null => {
	let url: URL;
	try {
		url = new URL(href);
	} catch {
		return null;
	}
	if (url.host !== host || url.search || url.hash) return null;
	const parts = url.pathname.replace(/^\/+|\/+$/g, "").split("/");
	const [owner, repo, kind, rkey, version] = parts;
	if (!(kind in KINDS) || !rkey || !isRecordKey(rkey)) return null;
	if (parts.length > (KINDS[kind] ? 5 : 4)) return null;
	if (version !== undefined && version !== "latest" && !/^\d+$/.test(version)) return null;
	return {
		owner: decodeURIComponent(owner),
		repo: decodeURIComponent(repo),
		rkey,
		isPull: KINDS[kind]
	};
};

export const ticketRefLabel = (target: TicketRefTarget, currentRepo: string): string =>
	`${`${target.owner}/${target.repo}` === currentRepo ? "" : `${target.owner}/${target.repo}`}#${target.rkey}`;

export const isTicketRefLabel = (label: string, target: TicketRefTarget): boolean =>
	label === `#${target.rkey}` || label === `${target.owner}/${target.repo}#${target.rkey}`;

export const ticketRefPath = (target: TicketRefTarget): string =>
	target.isPull
		? `/${target.owner}/${target.repo}/pulls/${target.rkey}/latest`
		: `/${target.owner}/${target.repo}/issues/${target.rkey}`;
