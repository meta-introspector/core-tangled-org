import { describe, expect, it } from "vitest";
import { mailClientFor } from "#lib/mailClient.ts";

describe("mailClientFor", () => {
	it("matches known providers by domain, ignoring case", () => {
		expect(mailClientFor("Alice@GMail.com")?.name).toBe("Gmail");
		expect(mailClientFor("bob@hotmail.com")?.name).toBe("Outlook");
		expect(mailClientFor("carol@pm.me")?.name).toBe("Proton Mail");
	});

	it("searches Gmail for the signup sender", () => {
		const url = new URL(mailClientFor("alice@gmail.com")!.url);
		expect(decodeURIComponent(url.hash)).toBe(
			"#search/from:noreply@notifs.tangled.org in:anywhere"
		);
	});

	it("returns nothing for unknown or self-hosted domains", () => {
		expect(mailClientFor("dave@tangled.org")).toBeUndefined();
		expect(mailClientFor("not-an-email")).toBeUndefined();
	});
});
