import { readFileSync } from "node:fs";

const host = (name: string) => `https://${name}.tngl.boltless.dev`;

// localinfra's env file has the dev pds admin password, so a local run needs no setup
const devPdsAdmin = () => {
	try {
		const env = readFileSync("../localinfra/pds.env", "utf8");
		return env.match(/^PDS_ADMIN_PASSWORD=(.+)$/m)?.[1];
	} catch {
		return undefined;
	}
};

const localIngestedToken = () => {
	try {
		const state = process.env.E2E_PC_STATE ?? "../.localinfra";
		return readFileSync(`${state}/data/deliberi/ingested.token`, "utf8").trim();
	} catch {
		return undefined;
	}
};

const loginThrough = (value = "minted") => {
	if (value !== "minted" && value !== "ui")
		throw new Error(`--login is ui or minted, not ${value}`);
	return value;
};

// every stack name resolves to the host's caddy in the browser
const browserArgs = ["--host-resolver-rules=MAP *.tngl.boltless.dev 127.0.0.1"];

// E2E_CHROMIUM swaps in a browser where playwright's download can't run
export const browserLaunch = {
	args: browserArgs,
	executablePath: process.env.E2E_CHROMIUM || undefined
};

export const config = {
	webUrl: process.env.E2E_WEB_URL ?? host("web"),
	pocketServiceDid: process.env.E2E_POCKET_SERVICE_DID ?? "did:web:web.tngl.boltless.dev",
	pdsUrl: process.env.E2E_PDS_URL ?? host("pds"),
	tranquilUrl: process.env.E2E_TRANQUIL_URL ?? host("tranquil"),
	delegatesUrl: process.env.E2E_DELEGATES_URL ?? host("delegates"),
	knotUrl: process.env.E2E_KNOT_URL ?? host("knot2"),
	hydrantUrl: process.env.E2E_HYDRANT_URL ?? host("hydrant"),
	bobbinUrl: process.env.E2E_BOBBIN_URL ?? host("bobbin"),
	spindleUrl: process.env.E2E_SPINDLE_URL ?? host("spindle"),
	// the service is named mirror here, not knotmirror
	knotmirrorUrl: process.env.E2E_KNOTMIRROR_URL ?? host("mirror"),
	sitesUrl: process.env.E2E_SITES_URL ?? host("sites"),
	ogreUrl: process.env.E2E_OGRE_URL ?? host("ogre"),
	// deliberi follows the bobbin url, so a run pointed at another bobbin gets its own deliberi
	deliberiUrl:
		process.env.E2E_DELIBERI_URL ??
		(process.env.E2E_BOBBIN_URL ?? host("bobbin")).replace("bobbin", "deliberi"),
	deliberiIngestedToken:
		process.env.E2E_DELIBERI_INGESTED_TOKEN ??
		(process.env.E2E_DELIBERI_URL || process.env.E2E_BOBBIN_URL
			? undefined
			: localIngestedToken()),
	knotDid: "did:web:knot2.tngl.boltless.dev",
	mirrorDid: "did:web:mirror.tngl.boltless.dev",
	spindleDid: "did:web:spindle.tngl.boltless.dev",
	sitesDid: "did:web:sites.tngl.boltless.dev",
	sitesDomain: process.env.E2E_SITES_DOMAIN ?? "sites.tngl.boltless.dev",
	// ssh isn't behind caddy, it's the port the compose file publishes
	knotSsh: process.env.E2E_KNOT_SSH ?? "127.0.0.1:2223",
	password: process.env.E2E_PASSWORD ?? "password",
	login: loginThrough(process.env.E2E_LOGIN),
	pdsAdminPassword: process.env.E2E_PDS_ADMIN_PASSWORD ?? devPdsAdmin()
};

export interface Account {
	name: string;
	handle: string;
	did: string;
}

export const handleOf = (name: string) => `${name}.pds.tngl.boltless.dev`;

const seed = (name: string, did: string): Account => ({ name, handle: handleOf(name), did });

// seeded by localinfra's init-data, so they exist on every stack
export const seeded = {
	alice: seed("alice", "did:plc:igzuueb63dytyy3tpaweofuu"),
	bob: seed("bob", "did:plc:xbserj4jfuhzkbl3mszkvvrb"),
	charlie: seed("charlie", "did:plc:pgkgoz6rpvmgynswviohltpx"),
	david: seed("david", "did:plc:ryxq2u2b6sadhhjflpwiefg4")
};

export const isSeeded = (account: Account) =>
	Object.values(seeded).some((known) => known.did === account.did);
export const authFile = (account: Account) => `.auth/${account.name}.json`;
