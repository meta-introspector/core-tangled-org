import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import type { Nsid } from "@atcute/lexicons/syntax";
import { describe, expect, it } from "vitest";
import { GET as metadataResponse } from "#routes/oauth-client-metadata.json/+server.ts";
import { GET as didResponse } from "#routes/.well-known/did.json/+server.ts";
import {
	delegatedScope,
	hasPinnedRpc,
	missingPermissions,
	type Permission
} from "#lib/auth/scopes.ts";
import metadata, {
	cliMetadata,
	loginScope,
	loopbackClientId,
	loopbackScopeFor,
	MANAGE_ACCOUNT_SCOPE
} from "#lib/oauth-client-metadata.ts";

const KNOT_WRITE_LXMS = [
	"com.atproto.repo.createRecord",
	"com.atproto.repo.putRecord",
	"com.atproto.repo.deleteRecord",
	"com.atproto.repo.uploadBlob",
	"org.tangled.repo.deleteRepo",
	"org.tangled.repo.mintLink",
	"org.tangled.review.submitPatch"
] as const;

const lexicons = path.resolve(import.meta.dirname, "../../../lexicons/org/tangled");

describe("oauth client scope", () => {
	it("grants any-audience RPC scopes for every lxm used in knot writes", () => {
		const granted = new Set(metadata.scope.split(" "));
		for (const lxm of KNOT_WRITE_LXMS) {
			expect(
				granted.has(`rpc:${lxm}?aud=*`),
				`The grant must include rpc:${lxm}?aud=* or the PDS rejects tokens minted for it.`
			).toBe(true);
		}
	});

	it.each(["org.tangled.temp.viewer.createToken", "org.tangled.temp.viewer.createSession"])(
		"grants rpc:%s?aud=* for the viewer cookies",
		(lxm) => {
			expect(metadata.scope.split(" ")).toContain(`rpc:${lxm}?aud=*`);
		}
	);

	it("grants repo scope over org.tangled.graph.attestation", () => {
		expect(metadata.scope.split(" ")).toContain("repo:org.tangled.graph.attestation");
	});

	it("pins every pocket method to pocket's service audience", () => {
		const granted = new Set(metadata.scope.split(" "));
		const methods = readdirSync(path.join(lexicons, "../../com/bad-example/pocket"))
			.filter((file) => file !== "defs.json")
			.map((file) => path.basename(file, ".json"));
		expect(methods).toContain("putRecord");
		for (const method of methods) {
			const rpc = `rpc:com.bad-example.pocket.${method}`;
			expect(granted).toContain(`${rpc}?aud=did:web:tangled.org%23tangled_pocket`);
			expect(granted).not.toContain(`${rpc}?aud=*`);
		}
	});

	it("registers account management for org sessions without asking for it at login", () => {
		expect(metadata.scope.split(" ")).toContain(MANAGE_ACCOUNT_SCOPE);
		expect(loginScope.split(" ")).not.toContain(MANAGE_ACCOUNT_SCOPE);
		expect(metadata.scope).toBe(`${loginScope} ${MANAGE_ACCOUNT_SCOPE}`);
	});

	it("requests no sh.tangled scopes", () => {
		const legacy = metadata.scope.split(" ").filter((scope) => scope.includes("sh.tangled."));
		expect(legacy).toEqual([]);
	});
});

const recordCollections = (dir: string): string[] =>
	readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
		const file = path.join(dir, entry.name);
		if (entry.isDirectory()) return recordCollections(file);
		const lexicon = JSON.parse(readFileSync(file, "utf8")) as {
			id: string;
			defs: { main?: { type?: string } };
		};
		return lexicon.defs.main?.type === "record" ? [lexicon.id] : [];
	});

// a knot holds these for a repo and no pds ever does, so the import never meets one
const knotOnly = ["org.tangled.space.indexer.allow", "org.tangled.space.indexer.blocks"];

describe("liar migration scope", () => {
	it("grants repo scope over every org.tangled record, since the import writes whatever the repo holds", () => {
		const wanted = recordCollections(lexicons)
			.filter((collection) => !knotOnly.includes(collection))
			.map((collection): Permission => ({
				resource: "repo",
				collection: collection as Nsid,
				actions: ["create"]
			}));
		expect(wanted.length).toBeGreaterThan(20);
		expect(missingPermissions(metadata.scope, wanted)).toEqual([]);
	});
});

describe("loopbackClientId", () => {
	it("keeps authorize URLs within chromium's referrer length limit", () => {
		const url = new URL("https://tngl.sh/oauth/authorize");
		url.searchParams.set(
			"client_id",
			loopbackClientId(
				"http://127.0.0.1:5173/oauth/callback",
				loopbackScopeFor(undefined, "did:web:localhost%3A2586")
			)
		);
		url.searchParams.set(
			"request_uri",
			`urn:ietf:params:oauth:request_uri:req-${"0".repeat(32)}`
		);
		expect(url.href.length).toBeLessThanOrEqual(4096);
	});

	it("preserves the login RPC grants without broadening Pocket access", () => {
		const scope = loopbackScopeFor();
		const rpc = loginScope
			.split(" ")
			.filter((grant) => grant.startsWith("rpc:"))
			.join(" ");
		expect(delegatedScope(scope, rpc)).toBe(rpc);
		const lxm = "com.bad-example.pocket.getRecord";
		expect(hasPinnedRpc(scope, lxm, "did:web:tangled.org#tangled_pocket")).toBe(true);
		expect(
			missingPermissions(scope, [{ resource: "rpc", lxm, aud: "did:web:other.test" }])
		).toHaveLength(1);
	});

	it("pins the local notification grant without also granting wildcard access", () => {
		const did = "did:web:localhost%3A2586";
		const scope = loopbackScopeFor(undefined, did);
		const lxm = "org.tangled.temp.notification.listNotifications";
		expect(hasPinnedRpc(scope, lxm, `${did}#tangled_deliberi`)).toBe(true);
		expect(
			missingPermissions(scope, [
				{ resource: "rpc", lxm, aud: "did:web:other.test#tangled_deliberi" }
			])
		).toHaveLength(1);
	});

	it("registers account management on top of the login scope", () => {
		const clientId = new URL(
			loopbackClientId("http://127.0.0.1:5173/oauth/callback", loopbackScopeFor())
		);
		const registered = clientId.searchParams.get("scope")!.split(" ");
		expect(registered).toContain(MANAGE_ACCOUNT_SCOPE);
		expect(loopbackScopeFor().split(" ")).not.toContain(MANAGE_ACCOUNT_SCOPE);
	});
});

describe("served scopes", () => {
	const url = new URL("https://app.test/oauth-client-metadata.json");
	const platform = {
		env: {
			BOBBIN_URL: "https://api.test",
			DELIBERI_URL: "https://deliberi.test",
			MIGRATOR_URL: "https://migrator.test",
			TANGLED_SITES_URL: "https://sites.test",
			MODERATION_SERVICE_DID: "did:web:labeler.test",
			POCKET_SERVICE_DID: "did:web:app.test"
		}
	} as unknown as App.Platform;

	it("advertises exact service references while keeping federation wildcarded", async () => {
		const res = await metadataResponse({
			url,
			request: new Request(url),
			platform
		} as Parameters<typeof metadataResponse>[0]);
		const { scope } = await res.json();
		const tokens: string[] = scope.split(" ");
		expect(tokens).toEqual(
			expect.arrayContaining([
				"rpc:org.tangled.feed.getTimeline?aud=did:web:api.test%23tangled_bobbin",
				"rpc:org.tangled.temp.account.listEmails?aud=did:web:deliberi.test%23tangled_deliberi",
				"rpc:org.tangled.temp.migrator.listTasks?aud=did:web:migrator.test%23tangled_migrator",
				"rpc:org.tangled.temp.repo.deploySite?aud=did:web:sites.test%23tangled_sites",
				"rpc:com.bad-example.pocket.getPreferences?aud=did:web:app.test%23tangled_pocket",
				"rpc:com.atproto.moderation.createReport?aud=did:web:labeler.test%23atproto_labeler",
				"rpc:org.tangled.temp.migrator.createTask?aud=did:web:migrator.test%23tangled_migrator",
				"rpc:org.tangled.temp.server.redeemInviteCode?aud=*",
				"rpc:farm.tranquil.delegation.authorize?aud=*"
			])
		);
		expect(tokens).not.toContain("rpc:org.tangled.feed.getTimeline?aud=*");
		expect(tokens).not.toContain("rpc:org.tangled.temp.migrator.createTask?aud=*");
		expect(scope).not.toMatch(/verifyEmail|getTrending/);
	});

	it("publishes Pocket at Bobbin without deriving the storage DID from Bobbin", async () => {
		const res = await didResponse({ platform, url } as Parameters<typeof didResponse>[0]);
		expect(res.headers.get("content-type")).toBe("application/did+json");
		expect(await res.json()).toMatchObject({
			id: "did:web:app.test",
			service: [
				{
					id: "#tangled_pocket",
					type: "TangledPocket",
					serviceEndpoint: "https://api.test"
				}
			]
		});
	});

	it("does not publish the Pocket DID document on a different host", async () => {
		const url = new URL("https://elsewhere.test/.well-known/did.json");
		const res = await didResponse({ platform, url } as Parameters<typeof didResponse>[0]);
		expect(res.status).toBe(404);
	});

	it("narrows stale controller RPC grants without adding methods or forwarding removed scopes", () => {
		const pinned = "rpc:org.tangled.feed.getTimeline?aud=did:web:api.test%23tangled_bobbin";
		const current = `atproto ${pinned} rpc:org.tangled.temp.repo.deploySite?aud=did:web:sites.test%23tangled_sites`;
		const old =
			"atproto rpc:org.tangled.feed.getTimeline?aud=* rpc:org.tangled.actor.getTrending?aud=*";
		expect(delegatedScope(old, current)).toBe(`atproto ${pinned}`);
	});

	it("keeps the compact loopback RPC grant when the PDS reorders its methods", () => {
		const a = "org.tangled.feed.getTimeline";
		const b = "org.tangled.temp.migrator.createTask";
		const wanted = `atproto rpc?lxm=${a}&lxm=${b}&aud=*`;
		expect(delegatedScope(`atproto rpc?lxm=${b}&lxm=${a}&aud=*`, wanted)).toBe(wanted);
	});
});

describe("cli client metadata", () => {
	it("is a native client that redirects to a loopback listener", () => {
		expect(cliMetadata.application_type).toBe("native");
		expect(cliMetadata.redirect_uris).toEqual(["http://127.0.0.1/oauth/callback"]);
		expect(cliMetadata.token_endpoint_auth_method).toBe("none");
		expect(cliMetadata.dpop_bound_access_tokens).toBe(true);
	});

	it("asks for the same scopes as a web login", () => {
		expect(cliMetadata.scope).toBe(loginScope);
		expect(cliMetadata.scope.split(" ")).not.toContain(MANAGE_ACCOUNT_SCOPE);
	});
});
