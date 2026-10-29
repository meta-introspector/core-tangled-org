import { describe, expect, it } from "vitest";
import { encodePathSegments } from "#lib/components/repo/urls.ts";

describe("encodePathSegments", () => {
	// resolve() drops a `(name)` segment as a sveltekit route group, so a folder named
	// `(app)` must reach it encoded or its link points at the parent folder
	it("encodes parentheses so route-group-looking folders survive resolve()", () => {
		expect(encodePathSegments("app/src/routes/(app)/+page.svelte")).toBe(
			"app/src/routes/%28app%29/%2Bpage.svelte"
		);
	});

	it("keeps slashes between segments and encodes characters that would end the path", () => {
		expect(encodePathSegments("docs/a#b/c?d.md")).toBe("docs/a%23b/c%3Fd.md");
	});
});
