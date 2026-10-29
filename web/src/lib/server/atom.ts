export interface AtomAuthor {
	name: string;
	email?: string;
}

export interface AtomEntry {
	title: string;
	link: string;
	updated: string;
	content: string;
	author?: AtomAuthor;
}

export interface AtomFeed {
	title: string;
	link: string;
	updated: string;
	entries: AtomEntry[];
}

const XML_ESCAPES: Record<string, string> = {
	"&": "&amp;",
	"<": "&lt;",
	">": "&gt;",
	'"': "&quot;",
	"'": "&apos;"
};

// eslint-disable-next-line no-control-regex
const INVALID_XML = /[\u0000-\u0008\u000b\u000c\u000e-\u001f￾￿]/g;

const escape = (text: string): string =>
	text.replace(INVALID_XML, "").replace(/[&<>"']/g, (c) => XML_ESCAPES[c]!);

const toIso = (date: string): string => {
	const parsed = new Date(date);
	return Number.isNaN(parsed.getTime()) ? new Date(0).toISOString() : parsed.toISOString();
};

const author = ({ name, email }: AtomAuthor): string =>
	`<author><name>${escape(name)}</name>${email ? `<email>${escape(email)}</email>` : ""}</author>`;

const entry = (e: AtomEntry): string =>
	[
		"<entry>",
		`<title>${escape(e.title)}</title>`,
		`<updated>${toIso(e.updated)}</updated>`,
		`<id>${escape(e.link)}</id>`,
		`<content type="html">${escape(e.content)}</content>`,
		`<link href="${escape(e.link)}" rel="alternate"></link>`,
		e.author ? author(e.author) : "",
		"</entry>"
	].join("");

export const renderAtom = (feed: AtomFeed): string =>
	[
		'<?xml version="1.0" encoding="UTF-8"?>',
		'<feed xmlns="http://www.w3.org/2005/Atom">',
		`<title>${escape(feed.title)}</title>`,
		`<id>${escape(feed.link)}</id>`,
		`<updated>${toIso(feed.updated)}</updated>`,
		`<link href="${escape(feed.link)}" rel="alternate" type="text/html"></link>`,
		...feed.entries.map(entry),
		"</feed>"
	].join("\n");
