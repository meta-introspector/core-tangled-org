export const INVALID_HANDLE = "handle.invalid";

export const profileIdentifier = (handle: string | undefined, did: string): string =>
	handle && handle !== INVALID_HANDLE ? handle : did;
