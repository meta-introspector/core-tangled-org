import { P256PrivateKey, Secp256k1PrivateKey, parsePrivateMultikey } from "@atcute/crypto";
import { readFile } from "node:fs/promises";

import { config } from "./config";
import { request, xrpc } from "./net";

// the harness signs as each service with the dev stack's keys
// deliberi is the rogue: every resolver accepts it, no repo lists it as a syncer
const DELIBERI_KEY = "z42tyjyKWD3oiGTK252Cev59cJc3S6AwX3DD197bdoG4oWfw";
const MIRROR_KEY = "z3vLgcS7nyy1AjRN93bVFrTgNR3R9HhMrb1s7HYxKHCEB6kv";
const BOBBIN_KEY = "z3vLg4BjdqqMP9QJpGLBCavGPt46ejPPQnA16DfqmE5AmAMV";

export const deliberiDid = `did:web:${new URL(config.deliberiUrl).host}`;
export const mirrorDid = config.mirrorDid;
export const spindleDid = config.spindleDid;
export const bobbinDid = `did:web:${new URL(config.bobbinUrl).host}`;

interface Signer {
	jwtAlg: string;
	sign: (data: Uint8Array) => Promise<Uint8Array>;
}

const keyOf = async (did: string): Promise<Signer> => {
	if (did === spindleDid) return P256PrivateKey.importRaw(await spindleScalar());
	if (did === deliberiDid) {
		const found = parsePrivateMultikey(DELIBERI_KEY);
		return P256PrivateKey.importRaw(found.privateKeyBytes);
	}
	const found = parsePrivateMultikey(did === mirrorDid ? MIRROR_KEY : BOBBIN_KEY);
	return Secp256k1PrivateKey.importRaw(found.privateKeyBytes);
};

// sec1 ec key: the 32 byte scalar sits after the version and octet string header
const spindleScalar = async () => {
	const pem = await readFile(`${process.env.E2E_PC_STATE}/data/spindle/key.pem`, "utf8");
	const der = Buffer.from(pem.replace(/-----[^-]+-----|\s/g, ""), "base64");
	const plain = der.indexOf(Buffer.from([0x02, 0x01, 0x01, 0x04, 0x20]));
	if (plain < 0) throw new Error("the spindle's pem has no plain scalar to import");
	return new Uint8Array(der.subarray(plain + 5, plain + 37));
};

// raw r||s signature, not der, which is what jwt wants
// a new jti each time, the replay guard refuses a reused one
export const serviceToken = async (iss: string, aud: string, lxm: string) => {
	const key = await keyOf(iss);
	const iat = Math.floor(Date.now() / 1000);
	const part = (claims: object) => Buffer.from(JSON.stringify(claims)).toString("base64url");
	const input = `${part({ alg: key.jwtAlg, typ: "JWT" })}.${part({
		iss,
		aud,
		lxm,
		iat,
		exp: iat + 55,
		jti: crypto.randomUUID()
	})}`;
	const signature = await key.sign(new TextEncoder().encode(input));
	return `${input}.${Buffer.from(signature).toString("base64url")}`;
};

export const asService = async (
	iss: string,
	aud: string,
	nsid: string,
	options: {
		base?: string;
		params?: Record<string, string>;
		json?: object;
		headers?: Record<string, string>;
	} = {}
) =>
	request(xrpc(options.base ?? config.knotUrl, nsid, options.params), {
		method: options.json ? "POST" : "GET",
		token: await serviceToken(iss, aud, nsid),
		json: options.json,
		headers: options.headers
	});
