import { json } from "@sveltejs/kit";
import { getConfig } from "#lib/server/config.ts";
import { hostForServiceDid } from "#lib/auth/agent.ts";
import { serviceNames } from "#lib/auth/services.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = ({ platform, url }) => {
	const { bobbinUrl, pocketServiceDid } = getConfig(platform);
	if (hostForServiceDid(pocketServiceDid) !== url.host)
		return new Response(null, { status: 404 });
	return json(
		{
			"@context": ["https://www.w3.org/ns/did/v1"],
			id: pocketServiceDid,
			service: [
				{
					id: `#${serviceNames.pocket}`,
					type: "TangledPocket",
					serviceEndpoint: new URL(bobbinUrl).origin
				}
			]
		},
		{ headers: { "content-type": "application/did+json" } }
	);
};
