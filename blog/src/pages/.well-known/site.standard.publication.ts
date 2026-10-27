import type { APIRoute } from "astro";
import { PUBLICATION_URI } from "../../lib/posts";

// standard.site verification: the publication record this site belongs to
export const GET: APIRoute = () =>
	new Response(PUBLICATION_URI, { headers: { "content-type": "text/plain; charset=utf-8" } });
