import { describe, expect, it, vi } from "vitest";
import oauthMetadata from "$lib/oauth-client-metadata";
import { missingPermissions } from "$lib/auth/scopes";

vi.mock("$lib/auth/agent", () => ({
	createClient: () => ({}),
	mintServiceAuth: async () => "token",
	serviceDidForHost: (host: string) => `did:web:${host}`,
	hostForServiceDid: () => null
}));

const { sitesPermissions, getDeployHistory } = await import("$lib/api/sites");
const { createAppviewClient } = await import("$lib/api/appview");
type AppviewContext = import("$lib/api/appview").AppviewContext;

const sites = new URL("https://sites.test");

describe("sites permissions", () => {
	it("covers every method the repo sites panel calls, the deploy history included", () => {
		const permissions = sitesPermissions(sites);
		expect(permissions).toHaveLength(5);
		expect(missingPermissions("atproto", permissions)).toEqual(permissions);
		expect(missingPermissions(oauthMetadata.scope, permissions)).toEqual([]);
		expect(permissions).toContainEqual({
			resource: "rpc",
			lxm: "org.tangled.temp.repo.deploySite",
			aud: "did:web:sites.test"
		});
		expect(permissions).toContainEqual({
			resource: "rpc",
			lxm: "org.tangled.temp.repo.getDeployHistory",
			aud: "did:web:sites.test"
		});
	});
});

describe("getDeployHistory", () => {
	const agent = { sub: "did:plc:alice" } as unknown as AppviewContext["agent"];

	const ctx = (body: unknown, seen: URL[]): AppviewContext =>
		createAppviewClient({
			apiUrl: "https://sites.test",
			agent,
			fetch: async (input) => {
				seen.push(input as URL);
				return new Response(JSON.stringify(body), {
					status: 200,
					headers: { "content-type": "application/json" }
				});
			}
		});

	const entry = {
		status: "failure",
		trigger: "push",
		branch: "main",
		dir: "/",
		commitSha: "0c4d0e9b",
		error: "knot unreachable",
		createdAt: "2026-07-01T10:00:00Z"
	};

	it("asks sites for the repo's deploys", async () => {
		const seen: URL[] = [];
		const history = await getDeployHistory(ctx({ deploys: [entry] }, seen), "did:plc:repo");
		expect(history.deploys).toEqual([entry]);
		expect(seen[0].pathname).toBe("/xrpc/org.tangled.temp.repo.getDeployHistory");
		expect(seen[0].searchParams.get("repoDid")).toBe("did:plc:repo");
	});

	it("reads a payload without the deploys key as an empty history", async () => {
		expect(await getDeployHistory(ctx({}, []), "did:plc:repo")).toEqual({ deploys: [] });
	});
});
