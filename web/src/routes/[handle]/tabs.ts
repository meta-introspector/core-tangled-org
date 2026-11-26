export const TABS = [
	"overview",
	"repos",
	"starred",
	"strings",
	"followers",
	"following",
	"members",
	"vouches",
	"settings"
] as const;
export type Tab = (typeof TABS)[number];

export const normalizeTab = (raw: string | null): Tab =>
	TABS.includes(raw as Tab) ? (raw as Tab) : "overview";
