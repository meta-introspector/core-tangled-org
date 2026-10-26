import { redirectRepoDidToKnot } from "#lib/server/gitHttp.ts";
import type { RequestHandler } from "./$types";

// the permalink clone url is the repo did on its own
export const GET: RequestHandler = redirectRepoDidToKnot("info/refs");
