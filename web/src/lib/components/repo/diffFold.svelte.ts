import { page } from "$app/state";
import { COOKIE, type DiffFold } from "#lib/components/repo/diffFold.ts";

let chosen = $state<DiffFold>();

export const preferredDiffFold = (stored: DiffFold | undefined = page.data.diffFold): DiffFold =>
	chosen ?? stored ?? "expanded";

export const saveDiffFold = (fold: DiffFold): void => {
	chosen = fold;
	document.cookie = `${COOKIE}=${fold}; path=/; max-age=31536000; samesite=lax`;
};
