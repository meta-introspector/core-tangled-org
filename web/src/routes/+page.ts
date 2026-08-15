import { browser } from "$app/environment";
import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "$lib/api/client";
import { httpStatusFor, toHttpError } from "$lib/api/load";
import { getProfile } from "$lib/api/records";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const viewer = parent.auth?.did;
	if (!viewer) return {};
	if (browser && sessionStorage.getItem("tangled.onboarding.profile") === viewer) return {};

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	try {
		await getProfile(ctx, viewer);
		if (browser) sessionStorage.removeItem("tangled.onboarding.profile");
	} catch (cause) {
		if (httpStatusFor(cause) === 404) redirect(307, "/welcome");
		toHttpError(cause, "Could not load profile");
	}

	return {};
};
