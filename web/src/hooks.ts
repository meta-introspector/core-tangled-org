import "#lib/twMergeConfig.ts";
import type { Transport } from "@sveltejs/kit/hooks";
import { blobTransport } from "#lib/api/blob.ts";

export const transport: Transport = {
	RepoBlobView: blobTransport
};
