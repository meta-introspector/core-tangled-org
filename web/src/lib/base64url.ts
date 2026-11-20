export const toBase64Url = (x: ArrayBuffer | Uint8Array) => {
	const bytes = x instanceof Uint8Array ? x : new Uint8Array(x);
	let raw = "";
	for (const byte of bytes) raw += String.fromCharCode(byte);
	return btoa(raw).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
};

export const fromBase64Url = (x: string) => {
	const raw = atob(
		x.replaceAll("-", "+").replaceAll("_", "/") + "=".repeat((4 - (x.length % 4)) % 4)
	);
	return Uint8Array.from(raw, (c) => c.charCodeAt(0));
};
