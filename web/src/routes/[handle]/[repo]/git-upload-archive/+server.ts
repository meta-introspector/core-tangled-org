import { redirectToKnot } from "#lib/server/gitHttp.ts";
import type { RequestHandler } from "./$types";

export const POST: RequestHandler = redirectToKnot("git-upload-archive");
