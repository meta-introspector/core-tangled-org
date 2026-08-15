import { browser } from "$app/environment";
import type { Did } from "@atcute/lexicons/syntax";
import * as v from "@atcute/lexicons/validations";

// atcute owns the oauth sessions. This file stores the account metadata, the order, and the
// active-account cookies.

export const CURRENT_DID_KEY = "tangled.currentDid";
export const CURRENT_HANDLE_KEY = "tangled.currentHandle";
const ACCOUNTS_KEY = "tangled.accounts";

// this aligns with the account cap of the appview.
export const MAX_ACCOUNTS = 20;

export interface AuthAccount {
	did: Did;
	handle: string;
	// in unix seconds, to align with the appview.
	addedAt: number;
}

// the parser for whatever localStorage returns. An entry that fails it is dropped.
const accountSchema = v.object({
	did: v.didString(),
	handle: v.string(),
	addedAt: v.optional(v.integer())
});

export const loadAccounts = (): AuthAccount[] => {
	if (!browser) return [];
	try {
		const raw = localStorage.getItem(ACCOUNTS_KEY);
		if (!raw) return [];
		const parsed: unknown = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		const accounts: AuthAccount[] = [];
		for (const entry of parsed) {
			const result = v.safeParse(accountSchema, entry);
			if (!result.ok) continue;
			accounts.push({
				did: result.value.did,
				handle: result.value.handle,
				addedAt: result.value.addedAt ?? 0
			});
		}
		return accounts;
	} catch {
		return [];
	}
};

export const saveAccounts = (accounts: readonly AuthAccount[]): void => {
	if (!browser) return;
	localStorage.setItem(ACCOUNTS_KEY, JSON.stringify(accounts));
};

// the stored sessions decide which accounts exist. The metadata only gives the order and the handle.
export const reconcileAccounts = (
	stored: readonly Did[],
	meta: readonly AuthAccount[]
): AuthAccount[] => {
	const storedSet = new Set(stored);
	const known = new Set(meta.map((account) => account.did));
	const ordered = meta.filter((account) => storedSet.has(account.did));
	for (const did of stored) {
		if (!known.has(did)) {
			ordered.push({ did, handle: did, addedAt: Math.floor(Date.now() / 1000) });
		}
	}
	return ordered;
};

// remove a duplicate account by did, keep the insertion order, and keep the original addedAt.
export const upsertAccount = (
	accounts: readonly AuthAccount[],
	account: AuthAccount
): AuthAccount[] => {
	const index = accounts.findIndex((existing) => existing.did === account.did);
	if (index >= 0) {
		const next = accounts.slice();
		next[index] = { ...account, addedAt: accounts[index].addedAt };
		return next;
	}
	if (accounts.length >= MAX_ACCOUNTS) return accounts.slice();
	return [...accounts, account];
};

export const dropAccount = (accounts: readonly AuthAccount[], did: Did): AuthAccount[] =>
	accounts.filter((account) => account.did !== did);

export const persistActive = (did: string, handle: string): void => {
	if (!browser) return;
	localStorage.setItem(CURRENT_DID_KEY, did);
	localStorage.setItem(CURRENT_HANDLE_KEY, handle);
	const secure = location.protocol === "https:" ? "; secure" : "";
	const attrs = `; path=/; max-age=31536000; samesite=lax${secure}`;
	document.cookie = `${CURRENT_DID_KEY}=${encodeURIComponent(did)}${attrs}`;
	document.cookie = `${CURRENT_HANDLE_KEY}=${encodeURIComponent(handle)}${attrs}`;
};

export const clearActive = (): void => {
	if (!browser) return;
	localStorage.removeItem(CURRENT_DID_KEY);
	localStorage.removeItem(CURRENT_HANDLE_KEY);
	document.cookie = `${CURRENT_DID_KEY}=; path=/; max-age=0; samesite=lax`;
	document.cookie = `${CURRENT_HANDLE_KEY}=; path=/; max-age=0; samesite=lax`;
};

export const readActiveDid = (): Did | null => {
	if (!browser) return null;
	const value = localStorage.getItem(CURRENT_DID_KEY);
	const result = v.safeParse(v.didString(), value);
	return result.ok ? result.value : null;
};
