import { isRedirect } from "@sveltejs/kit";
import { describe, expect, it } from "vitest";
import { GET } from "./+server";

const call = (search: string) =>
	GET({ url: new URL(`https://tangled.org/core${search}`) } as unknown as Parameters<
		typeof GET
	>[0]);

describe("GET /core", () => {
	it("answers go get with the module's go-import meta", async () => {
		const res = await call("?go-get=1");
		expect(res.headers.get("content-type")).toBe("text/html");
		await expect(res.text()).resolves.toBe(
			'<meta name="go-import" content="tangled.org/core git https://tangled.org/@tangled.org/core">'
		);
	});

	it("sends a browser to the core repo", async () => {
		const thrown = await Promise.resolve()
			.then(() => call(""))
			.catch((cause) => cause);
		expect(isRedirect(thrown) && [thrown.status, thrown.location]).toEqual([
			307,
			"/did:plc:j5hmlfdrwkvtxm7cjmu7j2is"
		]);
	});
});
