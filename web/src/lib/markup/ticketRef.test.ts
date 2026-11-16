import { describe, expect, it } from "vitest";
import { parseTicketUrl } from "#lib/markup/ticketRef.ts";

const parse = (path: string) => parseTicketUrl(`https://tangled.org${path}`, "tangled.org");

describe("parseTicketUrl", () => {
	it("reads repo ticket urls", () => {
		expect(parse("/ada.test/infra/issues/2321")).toEqual({
			repoPath: "/ada.test/infra",
			rkey: "2321",
			label: "ada.test/infra#2321"
		});
		expect(parse("/ada.test/infra/pulls/7/latest")?.rkey).toBe("7");
		expect(parse("/ada.test/infra/pulls/7/3")?.rkey).toBe("7");
	});

	it("reads repo did permalinks, which is what mentions link to", () => {
		expect(parse("/did%3Aplc%3Arepo/issues/456")).toEqual({
			repoPath: "/did%3Aplc%3Arepo",
			rkey: "456",
			label: "#456"
		});
	});

	it("rejects anything that isn't a ticket on this host", () => {
		for (const href of [
			"https://github.com/ada/infra/issues/2321",
			"https://tangled.org/ada.test/infra/issues/2321#comment-1",
			"https://tangled.org/ada.test/infra/issues/2321?x=1",
			"https://tangled.org/ada.test/infra/issues/2321/edit",
			"https://tangled.org/ada.test/infra/pulls/7/nope",
			"https://tangled.org/ada.test/infra/toString/1",
			"https://tangled.org/did%3Aplc%3Arepo/issues/456/edit",
			"https://tangled.org/ada.test/infra"
		])
			expect(parseTicketUrl(href, "tangled.org")).toBeNull();
	});
});
