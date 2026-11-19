import { json } from "@sveltejs/kit";
import { cliMetadata } from "#lib/oauth-client-metadata.ts";

export const GET = ({ url, request }) => {
	const forwardedProto = request.headers.get("x-forwarded-proto")?.split(",")[0].trim();
	const origin = forwardedProto ? `${forwardedProto}://${url.host}` : url.origin;

	return json({
		...cliMetadata,
		client_id: `${origin}/oauth-cli-client-metadata.json`,
		client_uri: origin
	});
};
