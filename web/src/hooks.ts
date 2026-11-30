import "#lib/twMergeConfig.ts";
import type { Reroute, Transport } from "@sveltejs/kit/hooks";
import { blobTransport } from "#lib/api/blob.ts";

export const reroute: Reroute = ({ url }) =>
	/^\/at(?::|%3[aA])/.test(url.pathname) ? "/at:" : undefined;

export const transport: Transport = {
	RepoBlobView: blobTransport
};
