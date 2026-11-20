import { json } from "@sveltejs/kit";
import metadata from "#lib/oauth-client-metadata.ts";
import { getConfig } from "#lib/server/config.ts";
import { requestOrigin } from "#lib/server/github/http.ts";

export const GET = ({ url, request, platform }) => {
	const origin = requestOrigin(url, request.headers);
	const { oauthClientKeys, oauthPrivateKeyJwt } = getConfig(platform);

	return json({
		...metadata,
		client_id: `${origin}/oauth-client-metadata.json`,
		client_uri: origin,
		redirect_uris: [`${origin}/oauth/callback`],
		...(oauthPrivateKeyJwt &&
			oauthClientKeys.length > 0 && {
				token_endpoint_auth_method: "private_key_jwt",
				token_endpoint_auth_signing_alg: "ES256",
				jwks_uri: `${origin}/oauth-jwks.json`
			})
	});
};
