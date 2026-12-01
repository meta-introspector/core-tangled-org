import type { Fetch } from "#lib/fetch.ts";
import { expect, it, vi } from "vitest";
import { reroute } from "./hooks.ts";
import { load } from "#routes/at[x+3a]/+page.server.ts";

const actor = "did:plc:mira";
const repo = "did:plc:fern";
const base = "/mira.test/fern";
const ticket = "org.tangled.track.ticket";
const patch = "org.tangled.review.patch";
const comment = "org.tangled.feed.comment";
const snippet = "org.tangled.snippet.string";
const star = "org.tangled.feed.star";
const manifest = "org.tangled.repo.manifest";
const uri = (did: string, collection: string, key: string) => `at://${did}/${collection}/${key}`;
const note = uri(actor, snippet, "note");
const pull = uri(repo, ticket, "pull");
const doc = { did: actor, handle: "mira.test", pds: "https://pds.test" };
const repoView = {
	uri: uri(repo, manifest, "self"),
	value: { declaration: { owner: actor, name: "Fern" } },
	knot: "did:web:knot.test"
};
const miniDoc = "blue.microcosm.identity.resolveMiniDoc";
const getRepo = "org.tangled.repo.getRepoByRepoDid";
const ref = (uri: string) => ({ $type: "com.atproto.repo.strongRef", uri });
const records: Record<string, object> = {
	[uri(repo, patch, "v2")]: { ticket: "pull" },
	[uri(repo, comment, "reply")]: {
		subject: ref(pull),
		replyTo: ref(uri(repo, comment, "parent"))
	},
	[uri(actor, comment, "reply")]: { subject: ref(note) },
	[uri(repo, comment, "bare")]: { subject: { uri: pull } },
	[uri(actor, star, "repo")]: { subject: { $type: `${star}#repo`, identity: repo } },
	[uri(actor, star, "note")]: { subject: { $type: `${star}#record`, record: ref(note) } }
};

const service = (recordResponse?: Response) =>
	vi.fn<Fetch>(async (input, init) => {
		const url = new URL(input instanceof Request ? input.url : String(input));
		const params = Object.fromEntries(url.searchParams);
		switch (url.pathname.slice("/xrpc/".length)) {
			case miniDoc:
				if (params.identifier === "fern.test")
					return Response.json({ did: repo, handle: "fern.test" });
				if ([actor, doc.handle].includes(params.identifier)) return Response.json(doc);
				break;
			case "org.tangled.query.enrichResponse": {
				const body = JSON.parse(String(init?.body));
				if (body.xrpc !== getRepo || body.params.repoDid !== repo) break;
				return Response.json({
					output: repoView,
					data: { [actor]: { [`${manifest}:.repo`]: { [miniDoc]: doc } } }
				});
			}
			case getRepo:
				if (params.repoDid === repo) return Response.json(repoView);
				break;
			case "com.atproto.repo.getRecord": {
				const key = uri(params.repo, params.collection, params.rkey);
				if (url.origin !== (params.repo === repo ? "https://knot.test" : doc.pds)) break;
				if (recordResponse) return recordResponse;
				if (records[key])
					return Response.json({
						uri: key,
						value: { $type: params.collection, ...records[key] }
					});
				break;
			}
			case "org.tangled.track.getTicketView":
				if ([pull, uri(repo, ticket, "issue")].includes(params.uri))
					return Response.json({
						uri: params.uri,
						repo: { did: repo, owner: doc, slug: "fern" },
						targetBranch: params.uri === pull ? "main" : undefined
					});
				break;
			case "org.tangled.temp.review.listPatches":
				if (params.ticket === pull)
					return Response.json({
						items: ["v1", "v2"].map((key) => ({ uri: uri(repo, patch, key) }))
					});
		}
		return new Response(null, { status: 404 });
	});

const request = (path: string, fetch: Fetch) => {
	const url = new URL(`https://tangled.org/${path}`);
	expect(reroute({ url, fetch: globalThis.fetch })).toBe("/at:");
	return load({ url, fetch } as Parameters<typeof load>[0]);
};

it.each([
	["at:/mira.test/org.tangled.actor.profile/self", "/mira.test"],
	[`at://mira.test/org.tangled.graph.follow/${actor}`, `/${actor}`],
	[encodeURIComponent(`at://mira.test/${snippet}/note`), "/strings/mira.test/note"],
	[`at://did:web:user.test%3A443/${snippet}/note`, "/strings/did:web:user.test%253A443/note"],
	[
		encodeURIComponent(`at://did:web:user.test%3A443/${snippet}/note`),
		"/strings/did:web:user.test%253A443/note"
	],
	[`at://${actor}/org.tangled.repo.declaration/fern`, `/${actor}/fern`],
	[`at://${actor}/${star}`, `/${actor}?tab=starred`],
	[`at://${actor}/${snippet}`, `/${actor}?tab=strings`],
	["at://mira.test/org.tangled.graph.follow", "/mira.test?tab=following"],
	["at://mira.test/org.tangled.graph.vouch", "/mira.test?tab=vouches"],
	["at://mira.test/org.tangled.repo.declaration", "/mira.test?tab=repos"]
])("redirects %s without any lookups", async (path, location) => {
	const fetch = service();
	await expect(request(path, fetch)).rejects.toMatchObject({ status: 307, location });
	expect(fetch).not.toHaveBeenCalled();
});

it.each([
	[`at://${actor}`, `/${actor}`],
	["at://mira.test", "/mira.test"],
	[`at://${repo}`, base],
	["at://fern.test", base],
	[uri(repo, manifest, "self"), base],
	[uri(repo, "org.tangled.git.refs", "self"), `${base}/branches`],
	[`at://${repo}/${ticket}`, `${base}/issues`],
	[`at://${repo}/${patch}`, `${base}/pulls`],
	[`at://${repo}/org.tangled.repo.artifact`, `${base}/tags`],
	[uri(repo, "org.tangled.repo.artifact", "release"), `${base}/artifacts/release`],
	[uri(repo, ticket, "issue"), `${base}/issues/issue`],
	[pull, `${base}/pulls/pull/latest`],
	[uri(repo, patch, "v2"), `/${actor}/fern/pulls/pull/1`],
	[uri(repo, comment, "reply"), `${base}/pulls/pull/latest#comment-reply`],
	[uri(repo, comment, "bare"), `${base}/pulls/pull/latest#comment-bare`],
	[uri(actor, comment, "reply"), `/strings/${actor}/note#comment-reply`],
	[uri(actor, star, "note"), `/strings/${actor}/note`],
	[uri(actor, star, "repo"), base]
])("resolves %s to %s", async (path, location) => {
	await expect(request(path, service())).rejects.toMatchObject({ status: 307, location });
});

it.each([
	["at:", 400],
	["at:///mira.test", 400],
	["at://bad", 400],
	["at%3A%252F%252Fmira.test", 400],
	[`at://${actor}/${ticket}/key/more`, 400],
	[`at://${actor}/app.bsky.feed.post/key`, 404],
	[`at://${actor}/org.tangled.actor.profile/no`, 404]
])("rejects %s before looking anything up", async (path, status) => {
	const fetch = service();
	await expect(request(path, fetch)).rejects.toMatchObject({ status });
	expect(fetch).not.toHaveBeenCalled();
});

it.each([
	[
		"substituted URI",
		Response.json({ uri: note, value: { $type: star, ...records[uri(actor, star, "repo")] } }),
		404
	],
	["oversized body", new Response("{}", { headers: { "content-length": "9999999" } }), 503],
	["private record", new Response(null, { status: 403 }), 404],
	["unavailable PDS", new Response(null, { status: 502 }), 503]
])("rejects %s", async (_, response, status) => {
	using deadline = vi.spyOn(AbortSignal, "timeout");
	const fetch = service(response);
	await expect(request(uri(actor, star, "repo"), fetch)).rejects.toMatchObject({ status });
	expect(deadline).toHaveBeenCalledWith(2_000);
	const recordFetch = fetch.mock.calls.find(([input]) => input instanceof Request)?.[0];
	expect(recordFetch).toMatchObject({
		credentials: "omit",
		redirect: "error",
		signal: expect.any(AbortSignal)
	});
});

it("leaves ordinary routes alone", () => {
	const url = new URL("https://tangled.org/mira.test/at://mira.test");
	expect(reroute({ url, fetch })).toBeUndefined();
});
