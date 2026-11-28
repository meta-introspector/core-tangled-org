import { expect, it, vi } from "vitest";
import { csr, load } from "./+page.server";

const fixture = (view: string, query = "") => {
	const setHeaders = vi.fn();
	const event = {
		params: { view },
		url: new URL(`https://tangled.test/settings/appearance/preview/${view}${query}`),
		setHeaders
	} as unknown as Parameters<typeof load>[0];
	return { event, setHeaders };
};

it.each(["missing", "constructor"])("rejects the unknown fixture %s", async (view) => {
	const { event, setHeaders } = fixture(view);
	await expect(async () => load(event)).rejects.toMatchObject({ status: 404 });
	expect(setHeaders).not.toHaveBeenCalled();
});

it.each([
	["", false],
	["?external=true", false],
	["?external=1&css=ignored", true]
] as const)(
	"only opens HTTPS resource directives for explicit opt-in (%s)",
	async (query, allowExternal) => {
		const { event, setHeaders } = fixture("issue", query);
		expect(await load(event)).toEqual({ view: "issue", allowExternal });
		expect(csr).toBe(false);
		const sources = allowExternal ? " https:" : "";
		expect(setHeaders).toHaveBeenCalledWith({
			"x-frame-options": "SAMEORIGIN",
			"cache-control": "private, no-store",
			"content-security-policy": `default-src 'none'; style-src 'unsafe-inline' 'self'${sources}; font-src 'self'${sources}; img-src data:${sources}; frame-ancestors 'self'; base-uri 'none'; form-action 'none'`
		});
	}
);
