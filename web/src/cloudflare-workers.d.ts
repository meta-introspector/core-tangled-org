declare module "cloudflare:workers" {
	export const env: { FEATURE_PREVIEWS?: { get(key: string): Promise<string | null> } };
	export function waitUntil(promise: Promise<unknown>): void;
}
