// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { Notification } from "#lib/components/landing/hero/notifications.ts";

/*
 * A snapshot of tangled.org's public timeline (recorded 2026-10-16), as the hero stack shows
 * it: the stand-in when no live timeline can be reached, and the stories' sample. Faces are
 * Bluesky CDN thumbnails; anyone whose face goes missing falls back to their initial. Times
 * are when each event happened; the stack replays them as if the newest just did.
 */
export const mockActivity: Notification[] = [
	{
		actor: {
			name: "mortn.space",
			href: "https://tangled.org/mortn.space",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:ocj7rljcr7ufzfrpcjosb6pr/bafkreigv54246ccumwctgizmll6oseval6cdgei7lu2wwzvuwxxrcw7uau",
			initial: "M"
		},
		verb: "starred",
		subject: {
			name: "eye-of-agamotto",
			href: "https://tangled.org/ngerakines.me/eye-of-agamotto",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:cbkjy5n7bk3ax2wplmtjofq2/bafkreias6srdyhszkjjubug6jcy4onpa3byeotsrjnz5g7rlxeoxq36zra",
			initial: "N"
		},
		at: "2026-10-16T11:56:47Z"
	},
	{
		actor: {
			name: "quine.de",
			href: "https://tangled.org/quine.de",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:z3mn5pnzs636br5ewqqsdyp3/bafkreigsgkly6j7aqwc3e5wbtrtq5xdo3eewqhj5cdu4l6adpsyyx4zpti",
			initial: "Q"
		},
		verb: "created",
		subject: {
			name: "nixray",
			href: "https://tangled.org/quine.de/nixray"
		},
		at: "2026-10-16T11:28:40Z"
	},
	{
		actor: {
			name: "fancy11111.eurosky.social",
			href: "https://tangled.org/fancy11111.eurosky.social",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:452ezvavrcxqjpcxgekxnuow/bafkreifvike6oaaqqx44j46zahwqxny3vzvfbaq6dl6oynejlwfzp6xboe",
			initial: "F"
		},
		verb: "starred",
		subject: {
			name: "atmosphereinabox",
			href: "https://tangled.org/kandake.africa/atmosphereinabox",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:lrphxvv25aibthe7xoc2eeyy/bafkreigqje4magyyqibendqfyaoohtc6mrjwzviiyg3bwovjeragalbsqm",
			initial: "K"
		},
		at: "2026-10-16T11:25:51Z"
	},
	{
		actor: {
			name: "hotsocket.fyi",
			href: "https://tangled.org/hotsocket.fyi",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:jlplwn5pi4dqrls7i6dx2me7/bafkreiaho2vtk3zx36neuldprfuserrgd62nqyf5tx3ridhattn5qbpuwq",
			initial: "H"
		},
		verb: "followed",
		subject: {
			name: "doshi.doll.systems",
			href: "https://tangled.org/doshi.doll.systems",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:tvzu5qjkjlu4ryv5rpch7sbr/bafkreicpqywjz5z5i7gfxcakzv4d7z7wvkfgubmn74ojs4kesvwug4eaui",
			initial: "D"
		},
		at: "2026-10-16T10:45:50Z"
	},
	{
		actor: {
			name: "olexsmir.xyz",
			href: "https://tangled.org/olexsmir.xyz",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:slhnamqkslwa5e5e5hrznbxr/bafkreifnti63mo3iiqt72oprjgsd5tzfw4erdbc3r36jglyflxeux2mg5i",
			initial: "O"
		},
		verb: "starred",
		subject: {
			name: "albedo",
			href: "https://tangled.org/okami.mom/albedo",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:3rwz3xfw2crswgifqgc3g7zh/bafkreidfir3gpv7hnpzzilr2fenaqswqqd2bazegq3nx5ix4vpfo4xbooi",
			initial: "O"
		},
		at: "2026-10-16T10:41:00Z"
	},
	{
		actor: {
			name: "darko.mx",
			href: "https://tangled.org/darko.mx",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:zyqefy6ntvyr66eiizlybp37/bafkreibf4xw4dhtzg4akgimi25cvm22hvkyghugsvqe6a57sh33abzekru",
			initial: "D"
		},
		verb: "created",
		subject: {
			name: "hori",
			href: "https://tangled.org/darko.mx/hori"
		},
		at: "2026-10-16T10:03:27Z"
	},
	{
		actor: {
			name: "lular.tngl.sh",
			href: "https://tangled.org/lular.tngl.sh",
			initial: "L"
		},
		verb: "created",
		subject: {
			name: "unlocker",
			href: "https://tangled.org/lular.tngl.sh/unlocker"
		},
		at: "2026-10-16T10:01:26Z"
	},
	{
		actor: {
			name: "indium114.tngl.sh",
			href: "https://tangled.org/indium114.tngl.sh",
			initial: "I"
		},
		verb: "starred",
		subject: {
			name: "tranquil-pds",
			href: "https://tangled.org/tranquil.farm/tranquil-pds",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:web:tranquil.tranquil.farm/bafkreicbwodexr36ecpbfckozrkrt3k77ncfzcyj2eplolwbyflg4br5p4",
			initial: "T"
		},
		at: "2026-10-16T09:15:23Z"
	},
	{
		actor: {
			name: "pacha.tngl.sh",
			href: "https://tangled.org/pacha.tngl.sh",
			initial: "P"
		},
		verb: "created",
		subject: {
			name: "embedded-rust-workshop",
			href: "https://tangled.org/pacha.tngl.sh/embedded-rust-workshop"
		},
		at: "2026-10-16T08:15:15Z"
	},
	{
		actor: {
			name: "lksz.name",
			href: "https://tangled.org/lksz.name",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:rs4airb6bdl5ytdz45e5kwmz/bafkreifg3arsqsmizusard77abukqrl676opku7gcvnojyj7pgxz4ecedi",
			initial: "L"
		},
		verb: "followed",
		subject: {
			name: "ngerakines.me",
			href: "https://tangled.org/ngerakines.me",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:cbkjy5n7bk3ax2wplmtjofq2/bafkreias6srdyhszkjjubug6jcy4onpa3byeotsrjnz5g7rlxeoxq36zra",
			initial: "N"
		},
		at: "2026-10-16T08:07:55Z"
	},
	{
		actor: {
			name: "zzstoatzz.io",
			href: "https://tangled.org/zzstoatzz.io",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:xbtmt2zjwlrfegqvch7fboei/bafkreiegehiwbazkkpp5nucenajtdjwinxrrnz7ukawpqnudbr47f44zhq",
			initial: "Z"
		},
		verb: "starred",
		subject: {
			name: "ds4-recipe",
			href: "https://tangled.org/astrra.space/ds4-recipe",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:nbfjoeficjzf3pejpontvril/bafkreieyrcbvuzmltuirmy64opbvee7ptjdw5sd6nr33ucsdfca6lfci7m",
			initial: "A"
		},
		at: "2026-10-16T07:45:56Z"
	},
	{
		actor: {
			name: "comail.at",
			href: "https://tangled.org/comail.at",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:yu6rmwoemqfnmsdkljyvmuhg/bafkreico7uucr3222ieegfgtdjcjrxardio7unwxexkjumfhyslpokwyai",
			initial: "C"
		},
		verb: "created",
		subject: {
			name: "relay",
			href: "https://tangled.org/comail.at/relay"
		},
		at: "2026-10-16T07:27:20Z"
	},
	{
		actor: {
			name: "thegabriel.eu",
			href: "https://tangled.org/thegabriel.eu",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:er3fe6bjsuhwchyfdwyygxud/bafkreibgbpmywbywvxmzkd7iycab4pnw4lysabrabhbjxoklyi23gknjiy",
			initial: "T"
		},
		verb: "starred",
		subject: {
			name: "tranquil-pds",
			href: "https://tangled.org/tranquil.farm/tranquil-pds",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:web:tranquil.tranquil.farm/bafkreicbwodexr36ecpbfckozrkrt3k77ncfzcyj2eplolwbyflg4br5p4",
			initial: "T"
		},
		at: "2026-10-16T07:02:27Z"
	},
	{
		actor: {
			name: "hewigovens.bsky.social",
			href: "https://tangled.org/hewigovens.bsky.social",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:6fvznu733cmyikhdcixici64/bafkreiaaorejc72kjcmui7h435hzvfo5amiqcfiftq3y5432zhkaa3h5cy",
			initial: "H"
		},
		verb: "followed",
		subject: {
			name: "mitchellh.com",
			href: "https://tangled.org/mitchellh.com",
			avatar: "https://cdn.bsky.app/img/avatar_thumbnail/plain/did:plc:onu3oqfahfubgbetlr4giknc/bafkreic3nuuvalpnu4t2cq2ovsxcb6w6aozlqgwhqlon3qg7nrtmsq5xfm",
			initial: "M"
		},
		at: "2026-10-16T06:23:48Z"
	},
	{
		actor: {
			name: "poacher.dev",
			href: "https://tangled.org/poacher.dev",
			initial: "P"
		},
		verb: "followed",
		subject: {
			name: "ellis.rocks",
			href: "https://tangled.org/ellis.rocks",
			initial: "E"
		},
		at: "2026-10-16T04:43:42Z"
	}
];
