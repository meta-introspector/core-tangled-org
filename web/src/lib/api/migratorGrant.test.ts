import { describe, expect, it } from "vitest";
import { consentWithheld } from "#lib/api/migratorGrant.ts";

describe("consentWithheld", () => {
	it("accepts a consent the delegation fully covers", () => {
		expect(
			consentWithheld({
				scopes: [{ scope: "atproto" }, { scope: "repo:org.tangled.repo?action=create" }]
			})
		).toBe(false);
	});

	it("refuses a scope the delegation withholds", () => {
		expect(
			consentWithheld({
				scopes: [
					{ scope: "atproto" },
					{ scope: "repo:org.tangled.repo?action=create", restricted: true }
				]
			})
		).toBe(true);
	});

	it("refuses a scope the delegation narrows", () => {
		expect(
			consentWithheld({
				scopes: [{ scope: "rpc:*?aud=*", effective_scope: "rpc:org.tangled.foo?aud=*" }]
			})
		).toBe(true);
	});

	it("accepts an effective scope equal to the requested one", () => {
		expect(
			consentWithheld({ scopes: [{ scope: "atproto", effective_scope: "atproto" }] })
		).toBe(false);
	});

	it("refuses a withheld permission set", () => {
		expect(
			consentWithheld({
				scopes: [],
				permission_sets: [{ include_scope: "include:org.tangled.x", restricted: true }]
			})
		).toBe(true);
	});
});
