import { redirect } from "@sveltejs/kit";
import type { PageLoad } from "./$types";

export const load: PageLoad = () => {
	redirect(307, "/did:plc:j5hmlfdrwkvtxm7cjmu7j2is");
};
