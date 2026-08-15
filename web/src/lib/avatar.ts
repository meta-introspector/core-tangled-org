// the service wants signed urls, and the secret stays server-side. This function points to
// the route that signs them.
export const avatarUrl = (did: string, width?: number): string =>
	`/avatar/${encodeURIComponent(did)}${width ? `?size=${width}` : ""}`;
