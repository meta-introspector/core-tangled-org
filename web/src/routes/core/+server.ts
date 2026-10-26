import { redirect } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";

// go needs a meta whose prefix is the module path itself, the repo page only
// has tangled.org/tangled.org/core
const GO_IMPORT =
	'<meta name="go-import" content="tangled.org/core git https://tangled.org/@tangled.org/core">';

export const GET: RequestHandler = ({ url }) => {
	if (url.searchParams.get("go-get") === "1") {
		return new Response(GO_IMPORT, { headers: { "content-type": "text/html" } });
	}
	redirect(307, "/did:plc:j5hmlfdrwkvtxm7cjmu7j2is");
};
