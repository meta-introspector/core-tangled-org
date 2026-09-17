import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const handle = decodeURIComponent(event.params.handle ?? "");
	const repo = decodeURIComponent(event.params.repo ?? "");
	return {
		meta: { noindex: true, title: `New issue · ${handle}/${repo}` }
	};
};
