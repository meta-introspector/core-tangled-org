import type { ListEmailItem } from "#lib/api/emails.ts";

export const sampleEmails: ListEmailItem[] = [
	{
		address: "alice@example.org",
		verified: true,
		primary: true,
		createdAt: "2026-07-28T09:00:00Z"
	},
	{
		address: "alice.work@example.com",
		verified: true,
		primary: false,
		createdAt: "2026-07-28T09:00:00Z"
	},
	{
		address: "alice.personal@example.net",
		verified: false,
		primary: false,
		createdAt: "2026-07-28T09:00:00Z"
	}
];
