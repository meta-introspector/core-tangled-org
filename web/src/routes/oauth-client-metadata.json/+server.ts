import { json } from "@sveltejs/kit";
import metadata from "#lib/oauth-client-metadata.ts";

export const GET = ({ url, request }) => {
	const forwardedProto = request.headers.get("x-forwarded-proto")?.split(",")[0].trim();
	const origin = forwardedProto ? `${forwardedProto}://${url.host}` : url.origin;

	return json({
		...metadata,
		client_id: `${origin}/oauth-client-metadata.json`,
		client_uri: origin,
		redirect_uris: [`${origin}/oauth/callback`]
	});
};
