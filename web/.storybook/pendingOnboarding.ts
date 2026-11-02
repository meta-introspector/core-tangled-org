import { installFetch } from "./installFetch.ts";

export const installPendingOnboarding = () =>
	installFetch((url) =>
		url.pathname === "/xrpc/com.bad-example.pocket.getPreferences"
			? Response.json({
					preferences: [
						{
							$type: "org.tangled.temp.actor.defs#onboardingPref",
							startedAt: "2026-10-01T00:00:00.000Z"
						}
					],
					rev: "1"
				})
			: undefined
	);
