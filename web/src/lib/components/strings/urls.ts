import { resolve } from "$app/paths";

export const stringHref = (ownerHandle: string, rkey: string) =>
	resolve(`/strings/${ownerHandle}/${rkey}` as "/");

export const stringRawHref = (ownerHandle: string, rkey: string) =>
	resolve(`/strings/${ownerHandle}/${rkey}/raw` as "/");
