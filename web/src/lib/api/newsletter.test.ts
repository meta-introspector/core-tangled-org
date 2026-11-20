import { describe, expect, it, vi } from "vitest";
import type { DeliberiContext } from "#lib/api/deliberi.ts";
import { newsletterScopeGranted, signupNewsletter } from "#lib/api/newsletter.ts";
import { didOf } from "#lib/api/syntax.ts";
import type { Fetch } from "#lib/fetch.ts";
import oauthMetadata from "#lib/oauth-client-metadata.ts";

const respond = (status: number, body?: unknown) =>
	vi
		.fn<Fetch>()
		.mockResolvedValue(
			body === undefined ? new Response("", { status }) : Response.json(body, { status })
		);

describe("signupNewsletter", () => {
	it("posts the address to deliberi's open signup procedure", async () => {
		const fetchMock = respond(200);
		await signupNewsletter("https://deliberi.test/", "alice@example.com", fetchMock);

		const [url, init] = fetchMock.mock.calls[0];
		expect(String(url)).toBe("https://deliberi.test/xrpc/org.tangled.temp.newsletter.signup");
		expect(init?.method).toBe("POST");
		expect(new Headers(init?.headers).get("authorization")).toBeNull();
		expect(JSON.parse(String(init?.body))).toEqual({ email: "alice@example.com" });
	});

	it("tells a rejected address apart from a service failure", async () => {
		await expect(
			signupNewsletter(
				"https://deliberi.test",
				"nope",
				respond(400, { error: "InvalidEmail", message: "invalid email address" })
			)
		).rejects.toThrow("Enter a valid email address.");
		await expect(
			signupNewsletter("https://deliberi.test", "a@b.co", respond(502))
		).rejects.toThrow("Couldn't sign you up. Try again later.");
		await expect(
			signupNewsletter(
				"https://deliberi.test",
				"a@b.co",
				vi.fn<Fetch>().mockRejectedValue(new TypeError("offline"))
			)
		).rejects.toThrow("Couldn't sign you up. Try again later.");
	});
});

describe("newsletterScopeGranted", () => {
	const holding = (scope: string) =>
		({
			aud: didOf("did:web:deliberi.test"),
			agent: { session: { token: { scope } } }
		}) as unknown as DeliberiContext;

	it("holds for a session signed in with the current scopes", () => {
		expect(newsletterScopeGranted(holding(oauthMetadata.scope))).toBe(true);
	});

	it("fails for a session signed in before the newsletter scopes existed", () => {
		const earlier = oauthMetadata.scope
			.split(" ")
			.filter((scope) => !scope.includes("Newsletter"))
			.join(" ");

		expect(newsletterScopeGranted(holding(earlier))).toBe(false);
		expect(newsletterScopeGranted(holding("atproto"))).toBe(false);
	});

	it("needs all three methods the card calls", () => {
		const withoutDismiss = oauthMetadata.scope
			.split(" ")
			.filter((scope) => !scope.includes("dismissNewsletter"))
			.join(" ");

		expect(newsletterScopeGranted(holding(withoutDismiss))).toBe(false);
	});
});
