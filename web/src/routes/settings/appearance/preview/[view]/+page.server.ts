import { error } from "@sveltejs/kit";
import { previewPages, type PreviewPage } from "#routes/settings/appearance/previewPages.ts";
import type { PageServerLoad } from "./$types";

export const csr = false;

export const load: PageServerLoad = ({ params, setHeaders, url }) => {
	if (!Object.hasOwn(previewPages, params.view)) error(404, "Unknown preview page");
	const allowExternal = url.searchParams.get("external") === "1";
	const external = allowExternal ? " https:" : "";
	setHeaders({
		"x-frame-options": "SAMEORIGIN",
		"content-security-policy": `default-src 'none'; style-src 'unsafe-inline' 'self'${external}; font-src 'self'${external}; img-src data:${external}; frame-ancestors 'self'; base-uri 'none'; form-action 'none'`,
		"cache-control": "private, no-store"
	});
	return { view: params.view as PreviewPage, allowExternal };
};
