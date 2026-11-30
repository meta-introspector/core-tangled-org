import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import fc from "fast-check";
import { regressions } from "#lib/testing/pbt.ts";
import { render } from "svelte/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ArtifactSummary } from "#lib/api/artifact.ts";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import { createArtifactDownload } from "#lib/components/repo/artifactDownload.svelte.ts";
import TagArtifacts from "#lib/components/repo/TagArtifacts.svelte";

const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";
const repoDid = "did:plc:repoproof";
const artifact: ArtifactSummary = {
	uri: "at://did:plc:repoproof/org.tangled.repo.artifact/3kabc",
	oid: "0123456789abcdef0123456789abcdef01234567",
	name: "release.tar.gz",
	blobCid: BLOB_CID,
	size: 2048,
	createdAt: "2026-07-28T09:00:00Z"
};
const repoWhere = (isPrivate: boolean) => ({ knot: "knot.test", private: isPrivate, repoDid });

const GRANTED = "atproto rpc:org.tangled.repo.mintLink?aud=*";
const LINK = `https://knot.test/xrpc/com.atproto.sync.getBlob?cid=${BLOB_CID}&did=did%3Aplc%3Arepoproof&token=link-token`;

const session = (scope = GRANTED) => {
	const handle = vi.fn(async () => Response.json({ token: "service-auth-jwt" }));
	const agent = { sub: "did:plc:nel", session: { token: { scope } }, handle };
	return { agent: agent as unknown as OAuthUserAgent, handle };
};

const knot = (
	response: Response = Response.json({ url: LINK, expiresAt: "2026-11-19T22:41:00.000Z" }),
	capabilities = ["knot-link"]
) => {
	const fetch = vi.fn(async (input: RequestInfo | URL) =>
		(input instanceof Request ? input.url : String(input)).endsWith("describeKnot")
			? Response.json({ capabilities })
			: response
	);
	vi.stubGlobal("fetch", fetch);
	const assign = vi.fn();
	vi.stubGlobal("location", { assign });
	return { fetch, assign };
};

const mints = (fetch: ReturnType<typeof knot>["fetch"]) =>
	fetch.mock.calls.filter(([url]) => String(url).endsWith("mintLink"));

const clicked = (download: ReturnType<typeof createArtifactDownload>, item = artifact) => {
	const event = { preventDefault: vi.fn() };
	download.click(event, item);
	return event;
};

describe("a click on an artifact", () => {
	afterEach(() => vi.unstubAllGlobals());

	it("leaves the link to the server route when public or signed out, and never mints", async () => {
		const { fetch, assign } = knot();
		const { agent, handle } = session();
		for (const [caller, isPrivate] of [
			[agent, false],
			[null, true]
		] as const) {
			const event = clicked(
				createArtifactDownload({ agent: caller }, () => repoWhere(isPrivate))
			);
			expect(event.preventDefault).not.toHaveBeenCalled();
		}
		await new Promise((resolve) => setTimeout(resolve, 10));
		expect(fetch).not.toHaveBeenCalled();
		expect(handle).not.toHaveBeenCalled();
		expect(assign).not.toHaveBeenCalled();
	});

	it("mints for a private repo and sends the browser to the link the knot minted", async () => {
		const { fetch, assign } = knot();
		const { agent } = session();
		const download = createArtifactDownload({ agent }, () => repoWhere(true));
		const event = clicked(download);

		expect(event.preventDefault).toHaveBeenCalledOnce();
		await vi.waitFor(() => expect(assign).toHaveBeenCalledOnce());
		const [[mintUrl, init]] = mints(fetch) as unknown as [[URL, RequestInit]];
		expect(String(mintUrl)).toBe("https://knot.test/xrpc/org.tangled.repo.mintLink");
		expect(JSON.parse(String(init.body))).toEqual({
			repo: repoDid,
			method: "com.atproto.sync.getBlob",
			params: { did: repoDid, cid: BLOB_CID },
			download: "release.tar.gz"
		});
		expect(assign).toHaveBeenCalledWith(LINK);
		expect(download.error).toBeUndefined();
	});

	it("only mints for the current signed-in private repo, using the clicked artifact", async () => {
		const names = fc
			.array(fc.constantFrom("release", "é", "#", "?", "%", " "), {
				minLength: 1,
				maxLength: 12
			})
			.map((parts) => `${parts.join("")}.tar.gz`);
		await regressions("proptest-regressions/artifact-links.jsonl").run(
			fc.asyncProperty(fc.nat(), names, async (id, name) => {
				const item = { ...artifact, name };
				const did = `did:plc:repo${id}`;
				const host = `knot-${id}.test`;
				const link = `https://${host}/xrpc/com.atproto.sync.getBlob?token=fake-link-${id}`;
				const { fetch, assign } = knot(
					Response.json({ url: link, expiresAt: "2026-11-19T22:41:00.000Z" })
				);
				const { agent, handle } = session();
				const auth = { agent: null as OAuthUserAgent | null };
				let home: { knot: string; private: boolean; repoDid?: string } = {
					knot: "other-knot.test",
					private: true,
					repoDid
				};
				const download = createArtifactDownload(auth, () => home);

				expect(clicked(download, item).preventDefault, "signed out").not.toHaveBeenCalled();
				auth.agent = agent;
				home = { knot: host, private: false, repoDid: did };
				expect(clicked(download, item).preventDefault, "public").not.toHaveBeenCalled();
				home = { knot: host, private: true };
				expect(
					clicked(download, item).preventDefault,
					"unresolved repo"
				).not.toHaveBeenCalled();
				await new Promise((resolve) => setTimeout(resolve, 0));
				expect(fetch).not.toHaveBeenCalled();
				expect(handle).not.toHaveBeenCalled();
				expect(assign).not.toHaveBeenCalled();

				home = { knot: host, private: true, repoDid: did };
				expect(
					clicked(download, item).preventDefault,
					"private member"
				).toHaveBeenCalledOnce();
				await vi.waitFor(() => expect(assign).toHaveBeenCalledExactlyOnceWith(link), {
					interval: 1
				});
				const [[destination, init]] = mints(fetch) as unknown as [[URL, RequestInit]];
				expect(String(destination)).toBe(`https://${host}/xrpc/org.tangled.repo.mintLink`);
				expect(JSON.parse(String(init.body))).toEqual({
					repo: did,
					method: "com.atproto.sync.getBlob",
					params: { did, cid: item.blobCid },
					download: name
				});
			})
		);
	}, 20_000);

	it("says so when this session was never granted mintLink", async () => {
		const { fetch, assign } = knot();
		const { agent } = session("atproto rpc:com.atproto.repo.createRecord?aud=*");
		const download = createArtifactDownload({ agent }, () => repoWhere(true));
		const event = clicked(download);

		await vi.waitFor(() => expect(download.error).toContain("Sign in again"));
		expect(event.preventDefault).toHaveBeenCalledOnce();
		expect(mints(fetch)).toEqual([]);
		expect(assign).not.toHaveBeenCalled();
	});

	it("says so when the knot doesn't hand out links, and mints nothing", async () => {
		const { fetch, assign } = knot(undefined, ["knot-repo-token-mint"]);
		const download = createArtifactDownload({ agent: session().agent }, () => ({
			...repoWhere(true),
			knot: "old-knot.test"
		}));
		const event = clicked(download);

		await vi.waitFor(() => expect(download.error).toContain("old-knot.test"));
		expect(event.preventDefault).toHaveBeenCalledOnce();
		expect(mints(fetch)).toEqual([]);
		expect(assign).not.toHaveBeenCalled();
	});

	it("shows a refused mint instead of doing nothing", async () => {
		const { assign } = knot(
			Response.json({ error: "Forbidden", message: "not a member" }, { status: 403 })
		);
		const download = createArtifactDownload({ agent: session().agent }, () => repoWhere(true));
		clicked(download);

		await vi.waitFor(() => expect(download.error).toBeTruthy());
		expect(assign).not.toHaveBeenCalled();
	});
});

describe("the artifact link", () => {
	it("keeps the server route as its href, even in a private repo", () => {
		const html = render(TagArtifacts, {
			props: {
				artifacts: [artifact],
				oid: artifact.oid,
				base: "/alice/tangled",
				repoDid,
				repo: repoWhere(true)
			},
			context: new Map([[AUTH_KEY, { agent: null } as unknown as Auth]])
		}).body;

		expect(html).toContain('href="/alice/tangled/artifacts/3kabc"');
	});
});
