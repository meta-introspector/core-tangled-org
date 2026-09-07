import { authedGet, authedPost, type AppviewContext } from "$lib/api/appview";
import type { XrpcRequestInit } from "$lib/api/client";
import { nsidOf } from "$lib/api/syntax";

interface DomainClaimResponse {
	domain?: string;
}

const GET_DOMAIN_CLAIM = nsidOf("org.tangled.temp.site.getDomainClaim");
const CLAIM_DOMAIN = nsidOf("org.tangled.temp.site.claimDomain");
const RELEASE_DOMAIN = nsidOf("org.tangled.temp.site.releaseDomain");
const GET_SITE_CONFIG = nsidOf("org.tangled.temp.repo.getSiteConfig");
const UPDATE_SITE_CONFIG = nsidOf("org.tangled.temp.repo.updateSiteConfig");
const DISABLE_SITE = nsidOf("org.tangled.temp.repo.disableSite");

export const getDomainClaim = async (
	ctx: AppviewContext,
	init?: XrpcRequestInit
): Promise<string | null> => {
	const res = await authedGet<DomainClaimResponse>(ctx, GET_DOMAIN_CLAIM, undefined, init);
	return res.domain ?? null;
};

export const claimDomain = (
	ctx: AppviewContext,
	domain: string,
	init?: XrpcRequestInit
): Promise<void> => authedPost(ctx, CLAIM_DOMAIN, { domain }, init).then(() => undefined);

export const releaseDomain = (
	ctx: AppviewContext,
	domain: string,
	init?: XrpcRequestInit
): Promise<void> => authedPost(ctx, RELEASE_DOMAIN, { domain }, init).then(() => undefined);

export interface SiteConfig {
	branch: string;
	dir: string;
	isIndex: boolean;
}

interface SiteConfigResponse {
	config?: SiteConfig;
}

export const getSiteConfig = async (
	ctx: AppviewContext,
	repoDid: string,
	init?: XrpcRequestInit
): Promise<SiteConfig | null> => {
	const res = await authedGet<SiteConfigResponse>(ctx, GET_SITE_CONFIG, { repoDid }, init);
	return res.config ?? null;
};

export interface SiteConfigParams {
	repoDid: string;
	name: string;
	rkey: string;
	knot: string;
	branch: string;
	dir: string;
	isIndex: boolean;
}

export const updateSiteConfig = (
	ctx: AppviewContext,
	params: SiteConfigParams,
	init?: XrpcRequestInit
): Promise<void> => authedPost(ctx, UPDATE_SITE_CONFIG, params, init).then(() => undefined);

export const disableSite = (
	ctx: AppviewContext,
	repoDid: string,
	init?: XrpcRequestInit
): Promise<void> => authedPost(ctx, DISABLE_SITE, { repoDid }, init).then(() => undefined);