import type { ParamMatcher } from "@sveltejs/kit";
import { parseRawCommit } from "$lib/api/repo";

// this matcher accepts a hash only, so a ref that is not a hash goes on to the
// commit page
export const match: ParamMatcher = (param) => parseRawCommit(param) !== null;
