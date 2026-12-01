declare const known: unique symbol;

// stars, pins and subscriptions are public pds records and must not point to a private repo
export type Public<T> = T & { readonly [known]: true };

export const ifPublic = <T extends { private: boolean }>(value: T): Public<T> | null =>
	value.private ? null : (value as Public<T>);

// manifest lexicon treats absent visibility as public
export const isPublicManifest = ({ visibility }: { visibility?: string }): boolean =>
	visibility === undefined || visibility === "public";
