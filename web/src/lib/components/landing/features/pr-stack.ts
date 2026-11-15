// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

/**
 * One stacked pull request, pushed four times. Change IDs are jj's — they survive every
 * push — while the commit hashes are new each round. Content from the reference homepage
 * (upon-showers-trinity-cooler.trycloudflare.com); v3's hashes are its, the rest invented.
 */
export interface Change {
	title: string;
	commit: string;
	added: number;
	removed: number;
}

export interface Version {
	label: string;
	/** The round's head commit, as the version picker shows it. */
	hash: string;
	age: string;
	/** Top of the stack first. */
	changes: Change[];
}

export const CHANGE_IDS = ["nrwxkupo", "yzmlqtsr", "ptnovxyu", "kwqzrmls"];

export const VERSIONS: Version[] = [
	{
		label: "v0",
		hash: "3d144742",
		age: "9d ago",
		changes: [
			{ title: "web: mirror badge", commit: "3d144742", added: 31, removed: 2 },
			{ title: "appview: show mirrored repos", commit: "8b2e0f71", added: 29, removed: 3 },
			{ title: "knotmirror: fetch upstream refs", commit: "c41d9a3e", added: 74, removed: 9 },
			{ title: "knotmirror: add mirror table", commit: "7f05b6d2", added: 180, removed: 2 }
		]
	},
	{
		label: "v1",
		hash: "23a1c3c9",
		age: "6h ago",
		changes: [
			{ title: "web: add a mirror badge", commit: "23a1c3c9", added: 44, removed: 5 },
			{
				title: "appview: show mirrored repos on profiles",
				commit: "e9d47b10",
				added: 35,
				removed: 6
			},
			{
				title: "knotmirror: fetch refs from upstream",
				commit: "5a3c82f7",
				added: 88,
				removed: 14
			},
			{ title: "knotmirror: add a mirror table", commit: "b06e1d94", added: 196, removed: 4 }
		]
	},
	{
		label: "v2",
		hash: "a23929f4",
		age: "3h ago",
		changes: [
			{
				title: "web: mirror badge and sync button",
				commit: "a23929f4",
				added: 58,
				removed: 10
			},
			{
				title: "appview: surface mirrored repos on profiles",
				commit: "4c8f1e27",
				added: 38,
				removed: 7
			},
			{
				title: "knotmirror: fetch refs from upstream knot",
				commit: "91b7d05a",
				added: 91,
				removed: 18
			},
			{
				title: "knotmirror: add a mirror table and migrations",
				commit: "d3e6a418",
				added: 205,
				removed: 4
			}
		]
	},
	{
		label: "v3",
		hash: "f9ef7093",
		age: "9s ago",
		changes: [
			{
				title: "web: mirror badge and a sync-now button",
				commit: "f9ef7093",
				added: 63,
				removed: 12
			},
			{
				title: "appview: surface mirrored repos on the profile page",
				commit: "100cb70b",
				added: 41,
				removed: 7
			},
			{
				title: "knotmirror: fetch refs from the upstream knot",
				commit: "35f4a5ec",
				added: 96,
				removed: 18
			},
			{
				title: "knotmirror: add a mirror table and its migrations",
				commit: "594838b6",
				added: 212,
				removed: 4
			}
		]
	}
];
