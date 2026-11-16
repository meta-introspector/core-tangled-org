import { dev } from "$app/env";
import { error } from "@sveltejs/kit";
import dolly from "#static/logos/dolly.svg?raw";
import type { RequestHandler } from "./$types";

const lightFill = "#0a0a0a";
const darkFill = "#fafafa";
const devTint = "#d97706"; // --color-foreground-warning
const nextTint = "#4338ca"; // --color-foreground-info

export const prerender = false;

export const GET: RequestHandler = ({ url, params }) => {
	const variant = params.variant;
	const fill = variant === "light" ? lightFill : variant === "dark" ? darkFill : null;
	if (!fill) error(404);

	const tint = dev ? devTint : url.hostname === "next.tangled.org" ? nextTint : null;
	const svg = dolly.replaceAll("currentColor", tint ?? fill);

	return new Response(svg, {
		headers: {
			"content-type": "image/svg+xml",
			"cache-control": dev ? "no-store" : "public, max-age=3600"
		}
	});
};
