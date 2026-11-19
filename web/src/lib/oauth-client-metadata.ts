import { didOf } from "#lib/api/syntax.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";
import type { Did } from "@atcute/lexicons/syntax";
import {
	DEFAULT_POCKET_DID,
	privateNotificationMethods,
	rpcServices,
	serviceAudience,
	type FixedService
} from "#lib/auth/services.ts";

const scopes = [
	"atproto",
	"blob:*/*",
	"identity:handle",
	"repo:org.tangled.feed.comment",
	"repo:org.tangled.feed.reaction",
	"repo:org.tangled.feed.subscription",
	"repo:org.tangled.snippet.string",
	"repo:org.tangled.actor.profile",
	"repo:org.tangled.feed.star",
	"repo:org.tangled.graph.follow",
	"repo:org.tangled.graph.vouch",
	"repo:org.tangled.graph.attestation",
	"repo:org.tangled.repo.artifact",
	"repo:org.tangled.repo.declaration",
	"repo:org.tangled.key.sshKey",
	"repo:org.tangled.key.unspecced.gpgKey",
	"repo:org.tangled.git.refs",
	"repo:org.tangled.graph.collaborator",
	"repo:org.tangled.knot.member",
	"repo:org.tangled.knot.block",
	"repo:org.tangled.label.definition",
	"repo:org.tangled.repo.manifest",
	"repo:org.tangled.repo.review.unspecced.round",
	"repo:org.tangled.review.patch",
	"repo:org.tangled.track.ticket",
	"repo:org.tangled.track.unspecced.milestone",
	"rpc:com.atproto.repo.createRecord?aud=*",
	"rpc:com.atproto.repo.deleteRecord?aud=*",
	"rpc:com.atproto.repo.getRecord?aud=*",
	"rpc:com.atproto.repo.putRecord?aud=*",
	"rpc:com.atproto.repo.uploadBlob?aud=*",
	"rpc:com.atproto.server.describeServer?aud=*",
	"rpc:org.tangled.temp.server.redeemInviteCode?aud=*",
	"rpc:org.tangled.temp.viewer.createSession?aud=*",
	"rpc:org.tangled.temp.viewer.createToken?aud=*",
	"rpc:org.tangled.secret.addSecret?aud=*",
	"rpc:org.tangled.secret.listSecrets?aud=*",
	"rpc:org.tangled.secret.removeSecret?aud=*",
	"rpc:org.tangled.webhook.createWebhook?aud=*",
	"rpc:org.tangled.webhook.deleteWebhook?aud=*",
	"rpc:org.tangled.webhook.listWebhookDeliveries?aud=*",
	"rpc:org.tangled.webhook.listWebhooks?aud=*",
	"rpc:org.tangled.webhook.retryWebhookDelivery?aud=*",
	"rpc:org.tangled.webhook.updateWebhook?aud=*",
	"rpc:org.tangled.ci.approvePipeline?aud=*",
	"rpc:org.tangled.ci.cancelPipeline?aud=*",
	"rpc:org.tangled.ci.declareRepo?aud=*",
	"rpc:org.tangled.ci.retryPipeline?aud=*",
	"rpc:org.tangled.event.notifyEvent?aud=*",
	"rpc:farm.tranquil.delegation.authorize?aud=*",
	"rpc:farm.tranquil.delegation.createAccount?aud=*",
	"rpc:farm.tranquil.delegation.listControlledAccounts?aud=*",
	"rpc:org.tangled.repo.createRepo?aud=*",
	"rpc:org.tangled.repo.deleteRepo?aud=*",
	"rpc:org.tangled.repo.getImportStatus?aud=*",
	"rpc:org.tangled.repo.mintLink?aud=*",
	"rpc:org.tangled.repo.mintToken?aud=*",
	"rpc:org.tangled.review.submitPatch?aud=*",
	"rpc:org.tangled.space.listSpaces?aud=*",
	"rpc:org.tangled.space.refreshLease?aud=*",
	"rpc:org.tangled.git.setDefaultBranch?aud=*",
	"rpc:org.tangled.git.receivePack?aud=*"
];

const escapeAudience = (audience: string) => audience.replace(/[%#]/g, encodeURIComponent);

const scopedRpc = (lxm: string, audience: string) => `rpc:${lxm}?aud=${escapeAudience(audience)}`;

export const loginScopeFor = (dids: Partial<Record<FixedService, Did>>): string =>
	[
		...scopes,
		...Object.entries(rpcServices).flatMap(([lxm, service]) => {
			if (!service) return [];
			const did = dids[service];
			return did ? [scopedRpc(lxm, serviceAudience(service, did))] : [];
		})
	].join(" ");

export const fallbackLoginScope = (pocketServiceDid = DEFAULT_POCKET_DID): string =>
	[
		...scopes,
		...Object.entries(rpcServices)
			.filter(([lxm]) => !privateNotificationMethods.has(lxm))
			.map(([lxm, service]) =>
				scopedRpc(
					lxm,
					service === "pocket" ? serviceAudience(service, pocketServiceDid) : "*"
				)
			)
	].join(" ");

export const loginScope = fallbackLoginScope();

// only org sessions request it, and the controller's grant decides whether they get it
export const MANAGE_ACCOUNT_SCOPE = "account:*?action=manage";

export default {
	client_id: "https://tangled.org/oauth-client-metadata.json",
	client_name: "Tangled",
	client_uri: "https://tangled.org",
	redirect_uris: ["https://tangled.org/oauth/callback"],
	grant_types: ["authorization_code", "refresh_token"],
	response_types: ["code"],
	token_endpoint_auth_method: "none",
	application_type: "web",
	dpop_bound_access_tokens: true,
	scope: `${loginScope} ${MANAGE_ACCOUNT_SCOPE}`
};

// the cli is a native app: it listens on 127.0.0.1 at a port it picks, the
// authorization server ignores the port of a loopback redirect anyway
export const cliMetadata = {
	client_name: "Tangled CLI",
	application_type: "native",
	grant_types: ["authorization_code", "refresh_token"],
	response_types: ["code"],
	redirect_uris: ["http://127.0.0.1/oauth/callback"],
	token_endpoint_auth_method: "none",
	dpop_bound_access_tokens: true,
	scope: loginScope
};

const rpcScope = /^rpc:([^?]+)\?aud=(.+)$/;

const groupedRpc = (methods: Iterable<string>, escapedAudience: string) =>
	`rpc?${Array.from(methods, (nsid) => `lxm=${nsid}`).join("&")}&aud=${escapedAudience}`;

export const loopbackScopeFor = (
	pocketServiceDid = DEFAULT_POCKET_DID,
	deliberiDid?: Did
): string => {
	const byAudience = new Map<string, string[]>();
	const rest: string[] = [];
	for (const scope of fallbackLoginScope(pocketServiceDid).split(" ")) {
		const match = rpcScope.exec(scope);
		if (match) {
			const [, lxm, audience] = match;
			const methods = byAudience.get(audience);
			if (methods) methods.push(lxm);
			else byAudience.set(audience, [lxm]);
		} else if (!scope.startsWith("repo:")) rest.push(scope);
	}
	if (deliberiDid)
		rest.push(
			groupedRpc(
				privateNotificationMethods,
				escapeAudience(serviceAudience("deliberi", deliberiDid))
			)
		);
	return [
		...rest,
		"repo:*",
		...Array.from(byAudience, ([audience, methods]) => groupedRpc(methods, audience))
	].join(" ");
};

const queryValue = (value: string) =>
	value.replace(/[%&=+# ]/g, (char) => (char === " " ? "+" : encodeURIComponent(char)));

export const loopbackClientId = (redirectUri: string, scope: string) =>
	`http://localhost?redirect_uri=${queryValue(redirectUri)}&scope=${queryValue(`${scope} ${MANAGE_ACCOUNT_SCOPE}`)}`;

export const oauthLoginScope = (config: {
	bobbinUrl: string;
	deliberiUrl: string;
	migratorUrl: string;
	pocketServiceDid: Did;
	sitesUrl: string;
	moderationServiceDid: string;
}): string =>
	loginScopeFor({
		bobbin: serviceDidForHost(config.bobbinUrl),
		deliberi: serviceDidForHost(config.deliberiUrl),
		migrator: serviceDidForHost(config.migratorUrl),
		pocket: config.pocketServiceDid,
		sites: serviceDidForHost(config.sitesUrl),
		moderation: config.moderationServiceDid ? didOf(config.moderationServiceDid) : undefined
	});
