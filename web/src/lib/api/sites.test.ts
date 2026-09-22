import { describe, expect, it, vi } from "vitest";
import oauthMetadata from "$lib/oauth-client-metadata";
import { missingPermissions } from "$lib/auth/scopes";

vi.mock("$lib/auth/agent", () => ({
	createClient: () => ({}),
	mintServiceAuth: async () => "token",
	serviceDidForHost: (host: string) => `did:web:${host}`,
	hostForServiceDid: () => null
}));

const { sitesPermissions } = await import("$lib/api/sites");

const sites = new URL("https://sites.test");

describe("sites permissions", () => {
	it("covers every method the repo sites panel calls, deploySite included", () => {
		const permissions = sitesPermissions(sites);
		expect(permissions).toHaveLength(4);
		expect(missingPermissions("atproto", permissions)).toEqual(permissions);
		expect(missingPermissions(oauthMetadata.scope, permissions)).toEqual([]);
		expect(permissions).toContainEqual({
			resource: "rpc",
			lxm: "org.tangled.temp.repo.deploySite",
			aud: "did:web:sites.test"
		});
	});
});
