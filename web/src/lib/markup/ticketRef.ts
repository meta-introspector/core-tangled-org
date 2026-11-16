import { isDid, isRecordKey } from "@atcute/lexicons/syntax";

export interface TicketRefTarget {
	repoPath: string;
	rkey: string;
	label: string;
}

const KINDS: Record<string, boolean> = { issues: false, pulls: true };

const decode = (segment: string): string | null => {
	try {
		return decodeURIComponent(segment);
	} catch {
		return null;
	}
};

export const parseTicketUrl = (href: string, host: string): TicketRefTarget | null => {
	let url: URL;
	try {
		url = new URL(href);
	} catch {
		return null;
	}
	if (url.host !== host || url.search || url.hash) return null;
	const parts = url.pathname.replace(/^\/+|\/+$/g, "").split("/");
	const did = decode(parts[0]);
	if (did && isDid(did) && Object.hasOwn(KINDS, parts[1])) {
		const [, , rkey] = parts;
		if (parts.length !== 3 || !isRecordKey(rkey)) return null;
		return { repoPath: `/${parts[0]}`, rkey, label: `#${rkey}` };
	}
	const [owner, repo, kind, rkey, version] = parts;
	if (!Object.hasOwn(KINDS, kind) || !rkey || !isRecordKey(rkey)) return null;
	if (parts.length > (KINDS[kind] ? 5 : 4)) return null;
	if (version !== undefined && version !== "latest" && !/^\d+$/.test(version)) return null;
	const ownerName = decode(owner);
	const repoName = decode(repo);
	if (!ownerName || !repoName) return null;
	return {
		repoPath: `/${owner}/${repo}`,
		rkey,
		label: `${ownerName}/${repoName}#${rkey}`
	};
};
