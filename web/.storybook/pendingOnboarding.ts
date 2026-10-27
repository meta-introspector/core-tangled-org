export const mintServiceAuth = (pathname: string) =>
	pathname.includes("getServiceAuth")
		? Response.json({ token: "service-jwt" })
		: Response.json({ error: "NotFound" }, { status: 404 });

export const installPendingOnboarding = () => {
	const original = window.fetch;
	window.fetch = async (input, init) => {
		const url = new URL(input instanceof Request ? input.url : String(input), location.href);
		if (url.pathname === "/xrpc/com.bad-example.pocket.getPreferences")
			return Response.json({
				preferences: [
					{
						$type: "org.tangled.temp.actor.defs#onboardingPref",
						startedAt: "2026-10-01T00:00:00.000Z"
					}
				],
				rev: "1"
			});
		return original(input, init);
	};
	return () => {
		window.fetch = original;
	};
};
