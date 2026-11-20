import { error, json } from "@sveltejs/kit";
import { publicJwks } from "#lib/server/clientAssertion.ts";
import { getConfig } from "#lib/server/config.ts";

export const GET = ({ platform }) => {
	const { oauthClientKeys } = getConfig(platform);
	if (oauthClientKeys.length === 0) error(404, "Not Found");
	return json(publicJwks(oauthClientKeys), {
		headers: { "cache-control": "public, max-age=300" }
	});
};
