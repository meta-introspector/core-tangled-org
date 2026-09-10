import { describe, it, expect } from "vitest";
import { encodeOgPayload, repoCard, issueCard, pullCard } from "$lib/seo/og";

describe("og card URL generation", () => {
	it("generates repository OG card URL with clean payload", () => {
		const url = repoCard(
			{ name: "core", ownerHandle: "tangled.org", ownerDid: "did:plc:123" },
			{ stars: 42, pulls: 5, issues: 12 },
			"https://ogre.tangled.network"
		);
		expect(url).toContain("https://ogre.tangled.network/card?payload=");
	});

	it("generates issue OG card URL", () => {
		const url = issueCard(
			{ name: "core", ownerHandle: "tangled.org" },
			{
				title: "fix critical bug",
				issueNumber: "3lbqxyz",
				state: "open",
				createdAt: "2026-03-01T00:00:00Z",
				author: { handle: "alice.tangled.org" }
			},
			"https://ogre.tangled.network"
		);
		expect(url).toContain("https://ogre.tangled.network/card?payload=");
	});

	it("generates pull request OG card URL", () => {
		const url = pullCard(
			{ name: "core", ownerHandle: "tangled.org" },
			{
				title: "add new feature",
				rkey: "3lbqabc",
				state: "open",
				createdAt: "2026-03-01T00:00:00Z",
				author: { handle: "bob.tangled.org" }
			},
			3,
			"https://ogre.tangled.network"
		);
		expect(url).toContain("https://ogre.tangled.network/card?payload=");
	});

	it("omits empty and null properties from encoded payload", () => {
		const payload = encodeOgPayload({
			type: "repository",
			repoName: "test",
			ownerHandle: "alice"
		});
		const decoded = JSON.parse(Buffer.from(payload, "base64url").toString("utf-8"));
		expect(decoded).toEqual({
			type: "repository",
			repoName: "test",
			ownerHandle: "alice"
		});
		expect(decoded.stars).toBeUndefined();
		expect(decoded.languages).toBeUndefined();
	});

	it("uses custom baseUrl when provided", () => {
		const url = repoCard(
			{ name: "core", ownerHandle: "tangled.org" },
			null,
			"https://ogre-dev.tangled.network"
		);
		expect(url).toContain("https://ogre-dev.tangled.network/card?payload=");
	});
});
