import { fromBase64Url, toBase64Url } from "#lib/base64url.ts";

const enc = new TextEncoder();

const keyFor = async (secret: string) =>
	crypto.subtle.importKey(
		"raw",
		await crypto.subtle.digest("SHA-256", enc.encode(secret)),
		"AES-GCM",
		false,
		["encrypt", "decrypt"]
	);

export const sha256Base64Url = async (value: string) =>
	toBase64Url(await crypto.subtle.digest("SHA-256", enc.encode(value)));

export const seal = async (value: unknown, secret: string) => {
	if (!secret) throw new Error("session secret is not configured");
	const iv = crypto.getRandomValues(new Uint8Array(12));
	const body = await crypto.subtle.encrypt(
		{ name: "AES-GCM", iv },
		await keyFor(secret),
		enc.encode(JSON.stringify(value))
	);
	return `${toBase64Url(iv)}.${toBase64Url(body)}`;
};

export const open = async <T>(value: string | undefined, secret: string): Promise<T | null> => {
	if (!value || !secret) return null;
	try {
		const [iv, body] = value.split(".");
		if (!iv || !body) return null;
		const plain = await crypto.subtle.decrypt(
			{ name: "AES-GCM", iv: fromBase64Url(iv) },
			await keyFor(secret),
			fromBase64Url(body)
		);
		return JSON.parse(new TextDecoder().decode(plain)) as T;
	} catch {
		return null;
	}
};
