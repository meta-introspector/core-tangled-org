import { redirectToKnot } from "#lib/server/gitHttp.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = redirectToKnot("info/refs");
