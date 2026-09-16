// display order only; not shared with appview's onboarding schema
export const WELCOME_STEPS = [
	{ key: "profile", label: "Profile" },
	{ key: "emails", label: "Emails" },
	{ key: "social", label: "Discover" },
	{ key: "keys", label: "SSH keys" },
	{ key: "finish", label: "Finish" }
] as const;

export type WelcomeStepKey = (typeof WELCOME_STEPS)[number]["key"];

export const WELCOME_TOTAL = WELCOME_STEPS.length;

export const LAST_STEP = WELCOME_TOTAL - 1;
